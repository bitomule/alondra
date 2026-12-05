// A fake `agy` for the Antigravity host's tests, run by the test's own Node. It speaks ACP over
// stdio and records what it receives under ALONDRA_FAKE_AGY_RECORD. Each prompt follows the
// steps of ALONDRA_FAKE_AGY_SCRIPT (a JSON array with one array of steps per prompt); every wait
// is on a message from the host, never on a timer.
//
// It does only what a real agy was seen to do. What it does that was never measured on a real agy is
// an assumption: an `// assumption:` comment says so where it does it, and each test that relies on
// one names it with the same comment (docs/reference/antigravity.md).
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, chmodSync, existsSync, mkdirSync, statSync, writeFileSync, writeSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';

const env = process.env;
const args = process.argv.slice(2);
const version = env.ALONDRA_FAKE_AGY_VERSION ?? '1.5.14';
const RECORDED_VALUES = ['TMPDIR', 'GEMINI_HOME', 'AGY_CLI_DISABLE_AUTO_UPDATE', 'AGY_ACP_FORCE_FILE_STORAGE', 'AGY_ADC_AUTH', 'SSH_CONNECTION', 'GOOGLE_CLOUD_PROJECT', 'GOOGLE_CLOUD_QUOTA_PROJECT', 'GOOGLE_CLOUD_LOCATION', 'GOOGLE_APPLICATION_CREDENTIALS', 'ALONDRA_WAIT_FILE'];

function record(name, value) {
  if (env.ALONDRA_FAKE_AGY_RECORD) appendFileSync(join(env.ALONDRA_FAKE_AGY_RECORD, name), JSON.stringify(value) + '\n');
}
const matches = (name) => env[name] === undefined ? null : env[name] === env.ALONDRA_FAKE_AGY_EXPECTED_KEY;
const digest = (name) => env[name] === undefined ? null : createHash('sha256').update(env[name]).digest('hex');
// Where Google's client libraries look for Application Default Credentials: the file
// GOOGLE_APPLICATION_CREDENTIALS names, else gcloud's own under HOME.
const defaultCredentials = () => (env.GOOGLE_APPLICATION_CREDENTIALS && existsSync(env.GOOGLE_APPLICATION_CREDENTIALS)) || (env.HOME && existsSync(join(env.HOME, '.config', 'gcloud', 'application_default_credentials.json')));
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
  const locked = join(env.TMPDIR, 'locked');
  mkdirSync(locked, { recursive: true }); writeFileSync(join(locked, 'kept'), ''); chmodSync(locked, 0o500);
}
// Diagnostics go to stderr, which the host drains and never keeps.
process.stderr.write('fake agy diagnostics\n');

// The fake stands only for `agy acp`; a test that runs it as anything else made a mistake, which ends it.
if (args[0] !== 'acp') { process.stderr.write('fake agy: only `acp` is faked\n'); process.exit(2); }

const send = (message) => writeSync(1, JSON.stringify({ jsonrpc: '2.0', ...message }) + '\n');
const reply = (id, result) => send({ id, result });
const refuse = (id, code, message, data) => send({ id, error: { code, message, ...(data ? { data } : {}) } });
const script = JSON.parse(env.ALONDRA_FAKE_AGY_SCRIPT ?? '[]');
const defaultTurn = [{ thought: 'Thinking about it' }, { message: 'Hello from Antigravity' }, { tool: 'echo hi' }, { end: 'end_turn' }];
const state = { model: 'gemini-4-carbon', level: 'medium', mode: 'default', session: env.ALONDRA_FAKE_AGY_SESSION_ID ?? 'fixture-acp-session-1', prompts: 0, requests: 0, tools: 0, ignoringTerm: false };
const MODELS = { 'gemini-4-carbon': 'Gemini 4 Carbon', 'gemini-4-neon': 'Gemini 4 Neon', 'fixture-model-extra': 'Fixture Extra' };
const LEVELS = { 'gemini-4-carbon': ['low', 'medium', 'high'], 'gemini-4-neon': ['low', 'medium', 'high', 'xhigh'], 'fixture-model-extra': ['low', 'medium', 'extra'] };
// assumption: agy offers an `auto` mode.
// agy 1.5.17 offers the modes `default`, `accept-edits` and `plan`, as measured.
const MODES = (env.ALONDRA_FAKE_AGY_MODES ?? 'default,accept-edits,plan').split(',');
const configOptions = () => [
  { id: 'model', name: 'Model', category: 'model', type: 'select', currentValue: state.model, options: Object.entries(MODELS).map(([value, name]) => ({ value, name })) },
  { id: 'thought_level', name: 'Thinking', category: 'thought_level', type: 'select', currentValue: state.level, options: LEVELS[state.model].map((value) => ({ value, name: value === 'xhigh' ? 'Extra' : value })) },
];
const opened = () => ({
  sessionId: state.session,
  models: { availableModels: Object.entries(MODELS).map(([modelId, name]) => ({ modelId, name })), currentModelId: state.model },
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
  // assumption: agy reports a command with `kind` `execute`, and its end with the output and exit code in `rawOutput` and the output again as text content.
  // assumption: agy names a command's tool call `run_command`, with its `CommandLine`, and titles it with the command line.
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
    update({ sessionUpdate: 'usage_update', used: 162, size: 1048576 });
    reply(id, { stopReason });
  };
  for (const step of turn) {
    if (step.thought) update({ sessionUpdate: 'agent_thought_chunk', content: { type: 'text', text: step.thought } });
    if (step.message) update({ sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: step.message } });
    if (step.tool) {
      const call = executeCall(step.tool);
      update(call);
      update({ sessionUpdate: 'tool_call_update', toolCallId: call.toolCallId, status: 'in_progress' });
      update({ sessionUpdate: 'tool_call_update', toolCallId: call.toolCallId, status: 'completed', rawOutput: { output: 'Command output:\nhi\n', exit_code: 0 }, content: [{ type: 'content', content: { type: 'text', text: 'Command output:\nhi\n' } }] });
    }
    // A process of agy's own, as a tool or an MCP server it starts, in agy's process group: it
    // ignores SIGTERM and records its PID under ALONDRA_FAKE_AGY_RECORD before the next step.
    if (step.child) {
      const holder = "process.on('SIGTERM', () => {}); setInterval(() => {}, 1 << 30);";
      const child = spawn(process.execPath, ['-e', holder], { stdio: 'ignore' });
      record('children.jsonl', { pid: child.pid });
    }
    // Ignoring SIGTERM, the fake stays alive until SIGKILL even once stdin closes.
    if (step.ignoreTerm) { state.ignoringTerm = true; process.on('SIGTERM', () => {}); setInterval(() => {}, 1 << 30); }
    if (step.permission) {
      const request = String(++state.requests);
      const options = step.permission.options ?? [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }];
      // assumption: agy names a tool of Alondra's MCP server `mcp_alondra_<tool>`.
      const call = { ...executeCall(step.permission.command ?? 'make test'), ...(step.permission.name ? { name: step.permission.name, title: step.permission.name } : {}) };
      update(call);
      const answered = answerRequest(request);
      send({ id: request, method: 'session/request_permission', params: { sessionId: state.session, toolCall: call, options } });
      if (step.permission.wait === false) continue;
      await answered;
      // assumption: agy asks again for a permission with the same id and question, and takes the answer it gets.
      if (step.permission.repeat) {
        const again = answerRequest(request);
        send({ id: request, method: 'session/request_permission', params: { sessionId: state.session, toolCall: call, options } });
        await again;
      }
      if (mine.cancelled) { finish('cancelled'); return; }
    }
    if (step.hold) {
      await mine.cancel;
      if (step.hold.ignoreCancel) return;
      finish('cancelled');
      return;
    }
    // assumption: agy answers a prompt with a JSON-RPC error carrying structured `data`.
    // assumption: a used-up quota arrives as an error whose structured `data` has the shape a test gives it.
    if (step.error) { if (current === mine) current = undefined; refuse(id, step.error.code, step.error.message ?? 'fixture error', step.error.data); return; }
    if (step.end) { finish(step.end); return; }
  }
  finish('end_turn');
}

function request(message) {
  const { id, method, params = {} } = message;
  if (env.ALONDRA_FAKE_AGY_SILENT_ON === method) return;
  if (env.ALONDRA_FAKE_AGY_EXIT_ON === method) process.exit(3);
  const signedOut = env.ALONDRA_FAKE_AGY_AUTH === 'signed_out';
  switch (method) {
    case 'initialize': {
      // agy answers `initialize` with this, as measured (docs/reference/antigravity.md); switches take parts out.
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
      if (!['oauth-personal', 'oauth-business', 'gemini-api-key', 'agent-platform'].includes(params.methodId)) { refuse(id, -32602, 'Invalid params'); return; }
      // assumption: agy signs in with `oauth-personal` or `oauth-business` through a browser, and answers `authenticate` only once that sign-in ends.
      if (params.methodId === 'oauth-personal' || params.methodId === 'oauth-business') return;
      // agy takes any key here: Google refuses a bad one only once a prompt reaches it.
      // Without a key, agy refuses at once, as measured.
      if (params.methodId === 'gemini-api-key' && !env.GEMINI_API_KEY && !params._meta?.apiKey) { refuse(id, -32602, 'GEMINI_API_KEY is not set; pass an API key in _meta.apiKey or set the GEMINI_API_KEY environment variable.'); return; }
      if (params.methodId === 'agent-platform') {
        // Without the project and the location agy refuses at once, whatever credentials it has, as measured.
        if (!env.GOOGLE_CLOUD_PROJECT || !env.GOOGLE_CLOUD_LOCATION) { refuse(id, -32602, 'A project and location from GOOGLE_CLOUD_PROJECT and GOOGLE_CLOUD_LOCATION or from settings.json gcp.project and gcp.location (with Application Default Credentials) must be set for Agent Platform authentication.'); return; }
        // Without Application Default Credentials it refuses too, even with a key, as measured.
        if (!defaultCredentials()) { refuse(id, -32603, "Couldn't sign in: failed to load Application Default Credentials: google: could not find default credentials."); return; }
      }
      // assumption: agy accepts `agent-platform` once it finds Application Default Credentials, without opening a browser sign-in.
      reply(id, {});
      return;
    case 'session/new':
      // Not signed in, agy refuses a new session with -32000, as measured.
      if (signedOut) { refuse(id, -32000, 'Authentication required'); return; }
      reply(id, opened());
      return;
    case 'session/resume':
      // assumption: agy refuses to resume a session of an account that is not signed in with -32000, as it refuses `session/new`.
      if (signedOut) { refuse(id, -32000, 'Authentication required'); return; }
      // agy refuses to resume a session it does not hold with -32603, as measured.
      if (env.ALONDRA_FAKE_AGY_RESUME === 'unknown') { refuse(id, -32603, 'Internal error'); return; }
      state.session = params.sessionId;
      // agy answers `session/resume` with the session's models, modes and config options, as `session/new` does, as measured.
      reply(id, opened());
      return;
    case 'session/set_config_option':
      // assumption: agy keeps a thinking level across a change of model only when the new model offers it, and otherwise falls back to `medium`.
      if (params.configId === 'model' && LEVELS[params.value]) { state.model = params.value; if (!LEVELS[state.model].includes(state.level)) state.level = 'medium'; }
      else if (params.configId === 'thought_level' && LEVELS[state.model].includes(params.value)) state.level = params.value;
      else {
        // assumption: agy refuses a model or a thinking level it does not offer with -32602.
        refuse(id, -32602, 'Invalid params'); return;
      }
      reply(id, { configOptions: configOptions() });
      return;
    case 'session/set_mode':
      if (!MODES.includes(params.modeId)) { refuse(id, -32602, 'Invalid params'); return; }
      state.mode = params.modeId;
      reply(id, {});
      return;
    case 'session/close':
      reply(id, {});
      return;
    case 'session/prompt':
      void runPrompt(id);
      return;
    // The host never loads or lists a session: the fake answers neither, though agy offers both.
    default:
      refuse(id, -32601, 'Method not found');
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
// assumption: agy ends when its input closes.
input.on('close', () => { if (!state.ignoringTerm) process.exit(0); });
