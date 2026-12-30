// implements: antigravity
import assert from 'node:assert/strict';
import { chmodSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import test from 'node:test';
import { AntigravitySession } from './antigravity-session.js';
import { InputNotOffered } from './host-session.js';

export const ROOT = process.env.TEST_TMPDIR ?? tmpdir();
export const FAKE = resolve('agent-host/fake-agy-acp.mjs');

// The Node binary itself: process.execPath is rules_js's launcher, which needs the test's environment.
export const NODE = realpathSync(process.env.JS_BINARY__NODE_BINARY ?? process.execPath);
export const SESSION = '00000000-0000-4000-8000-000000000002';
export const input = (n) => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
export const KEY = 'fixture-key-0001';
export const MCP_COMMAND = '/Users/ana/.alondra/bin/alondra';
export const method = (name) => (event) => event.type === 'sdk' && event.payload.method === name;
export const notOffered = (code) => (error) => error instanceof InputNotOffered && error.code === code;

export function lines(path) {
  try { return readFileSync(path, 'utf8').trim().split('\n').filter(Boolean).map((line) => JSON.parse(line)); }
  catch (error) { if (error.code === 'ENOENT') return []; throw error; }
}

export const CASES = readdirSync(resolve('agent-host')).filter((file) => /^antigravity-.+-cases\.mjs$/.test(file)).map((file) => resolve('agent-host', file));
export const namedAssumptions = (text) => [...text.matchAll(/^\s*\/\/ assumption: (.+)$/gm)].map((match) => match[1].trim());

/** The text of the test whose code is at `line` of `file`: from its `test(` to the next one. */
export function testAt(file, line) {
  const source = readFileSync(file, 'utf8').split('\n');
  let start = line - 1;
  while (start > 0 && !/^\s*test\(/.test(source[start])) start -= 1;
  let end = line;
  while (end < source.length && !/^\s*test\(/.test(source[end])) end += 1;
  return source.slice(start, end).join('\n');
}

function scriptFile(home, script) {
  const path = join(home, 'script.json');
  writeFileSync(path, JSON.stringify(script));
  return `@${path}`;
}

export function fixture(t, { env = {}, settings = {}, worker = {}, config = {}, script, scriptOf } = {}) {
  // The test that asks for this fixture names, with `// assumption:` comments, the claims the fake
  // makes for it: the first frame of a file of cases is that test's.
  const caller = new Error().stack.split('\n').map((frame) => /agent-host\/(antigravity-.+-cases\.mjs):(\d+):\d+\)?$/.exec(frame)).find(Boolean);
  const named = new Set(namedAssumptions(testAt(resolve('agent-host', caller[1]), Number(caller[2]))));
  const home = mkdtempSync(join(ROOT, 'agy-'));
  const record = join(home, 'record'); mkdirSync(record);
  const state = join(home, 'hosts', 'execution'); mkdirSync(state, { recursive: true, mode: 0o700 });
  chmodSync(join(home, 'hosts'), 0o700);
  const events = []; const waiting = []; const sessions = [];
  const base = {
    executable: NODE, cwd: home,
    env: {
      HOME: home, PATH: '/usr/bin:/bin', ALONDRA_HOME: home, ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_DOMAIN_PROTOCOL: '2',
      ALONDRA_SESSION_ID: 'fixture-node', ALONDRA_PROVIDER: 'antigravity', ALONDRA_FAKE_AGY_RECORD: record, ALONDRA_FAKE_AGY_EXPECTED_KEY: KEY,
      ...(script || scriptOf ? { ALONDRA_FAKE_AGY_SCRIPT: scriptFile(home, scriptOf ? scriptOf(realpathSync(home)) : script) } : {}), ...env,
    },
    sessionId: SESSION, stateDirectory: state, accountId: 'default', hostRelease: 'fixture-release',
    worker: { plugins: [], disallowed_tools: [], settings: { antigravity: { access: 'google', instructions: 'Node instructions', mcp_servers: { alondra: { command: MCP_COMMAND, args: ['mcp-node'] } }, ...settings } }, ...worker },
    observe(observation) {
      events.push(observation);
      for (const waiter of waiting.splice(0)) waiter();
      return events.length;
    },
    ...config,
  };
  const start = (overrides = {}) => {
    const session = new AntigravitySession({ ...base, ...overrides }, { argvPrefix: [FAKE] });
    sessions.push(session);
    return session;
  };
  const session = start();
  t.after(async () => {
    try {
      for (const each of sessions) { each.close(); await each.finished; }
      const made = new Set(lines(join(record, 'assumptions.jsonl')));
      assert.deepEqual([...named].sort(), [...made].sort(), 'the test names exactly the assumptions the fake made for it');
    } finally { rmSync(home, { recursive: true, force: true }); }
  });
  const next = async (predicate, from = 0) => {
    for (;;) {
      const found = events.slice(from).find(predicate);
      if (found) return found;
      await new Promise((resolve) => waiting.push(resolve));
    }
  };
  return {
    session, start, home, state, record, base, events, next,
    messages: () => lines(join(record, 'messages.jsonl')),
    starts: () => lines(join(record, 'starts.jsonl')),
  };
}

export const request = (event, events) => ({ request_id: event.request_id, epoch: events.indexOf(event) + 1, kind: event.kind, tool_use_id: event.tool_use_id, asked: JSON.parse(JSON.stringify(event.payload)) });
export const responseTo = (messages, id) => messages.find((message) => message.id === id && message.method === undefined);
export const prompts = (messages) => messages.filter((message) => message.method === 'session/prompt');

export function keyFolder(t, text = KEY) {
  const folder = mkdtempSync(join(ROOT, 'agy-key-'));
  t.after(() => rmSync(folder, { recursive: true, force: true }));
  const key = join(folder, 'gemini-api-key');
  writeFileSync(key, `${text}\n`, { mode: 0o600 });
  return { folder, key };
}

// The daemon's own list (`CREDENTIAL_VARIABLES`) and its key file rule, which this host keeps too.
export const SHARED_RULES = JSON.parse(readFileSync(resolve('crates/core/fixtures/antigravity-credentials.json'), 'utf8'));
export const credentialKeys = SHARED_RULES.credential_variables;
export const credentials = (env) => Object.fromEntries(credentialKeys.filter((key) => key in env).map((key) => [key, env[key]]));

/** Runs one turn of `steps` in `mode` and returns how the host answered each request and which reached a decision. */
export async function answered(t, steps, { mode = 'default', env = {}, settings = {} } = {}) {
  const asked = (home) => typeof steps === 'function' ? steps(home) : steps;
  const f = fixture(t, { scriptOf: (home) => [[...asked(home).map((permission) => ({ permission })), { end: 'end_turn' }]], env, settings: { ...(mode === 'default' ? {} : { initial_mode: mode }), ...settings } });
  await f.session.offer(input(3), 'Work');
  let from = 0;
  const decisions = [];
  for (;;) {
    const next = await Promise.race([f.next((event) => event.type === 'decision_requested', from), f.next(method('alondra/promptEnded'))]);
    if (next.type !== 'decision_requested') break;
    from = f.events.indexOf(next) + 1;
    decisions.push(next);
    f.session.respond(request(next, f.events), { behavior: 'allow', updated_input: { optionId: 'allow' } });
  }
  const messages = f.messages();
  const byHost = asked(realpathSync(f.home)).map((_, at) => decisions.some((event) => event.request_id === `string:${at + 1}`) ? 'decision' : responseTo(messages, String(at + 1))?.result.outcome.optionId);
  return { f, decisions, byHost, modes: messages.filter((message) => message.method === 'session/set_mode').map((message) => message.params.modeId) };
}

export const LOGGED = { ALONDRA_FAKE_AGY_LOG: '1' };
export const endedAt = async (f, n) => (await f.next((event) => method('alondra/promptEnded')(event) && event.payload.params.inputId === input(n))).payload.params;
