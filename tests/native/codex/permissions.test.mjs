// implements: node-environment/codex-permissions
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { CodexSession } from '../../../agent-host/codex-session.js';

const MARKER = 'ALONDRA_PERMISSIONS:';

function sse(response, item, id) {
  response.writeHead(200, { 'content-type': 'text/event-stream' });
  const send = (type, value) => response.write(`event: ${type}\ndata: ${JSON.stringify({ type, ...value })}\n\n`);
  send('response.created', { response: { id, object: 'response', status: 'in_progress', output: [] } });
  send('response.output_item.added', { output_index: 0, item });
  send('response.output_item.done', { output_index: 0, item });
  send('response.completed', { response: { id, object: 'response', status: 'completed', output: [item], usage: { input_tokens: 16, output_tokens: 4, total_tokens: 20, input_tokens_details: { cached_tokens: 0 }, output_tokens_details: { reasoning_tokens: 0 } } } });
  response.end();
}
const message = (text, id) => ({ type: 'message', id, role: 'assistant', status: 'completed', content: [{ type: 'output_text', text, annotations: [] }] });

/** Runs every command of a turn through Codex's own command tool and prints whether each succeeded. */
const script = (commands, escalated) => `const ran = {};
for (const [name, cmd] of Object.entries(${JSON.stringify(commands)})) {
  const result = await tools.exec_command({ cmd: cmd + ' && echo COMMAND_SUCCEEDED', yield_time_ms: 10000${escalated ? ", sandbox_permissions: 'require_escalated', justification: 'Fixture asks to run this command'" : ''} });
  ran[name] = result.output.includes('COMMAND_SUCCEEDED');
}
text('${MARKER}' + JSON.stringify(ran));`;

/** Hands every command to Alondra in one call, as a node does, and prints whether the call went through. */
const handed = (commands) => `const result = await tools.mcp__alondra__run_command(${JSON.stringify({ commands: commands.map((command) => ({ arguments: ['/bin/sh', '-c', command] })) })});
text('${MARKER}' + JSON.stringify(result.isError ? 'refused' : 'handed'));`;

/** Stands in for Alondra: it runs what `run_command` hands it as the daemon does, outside Codex's sandbox. */
const ALONDRA_MCP = `#!/usr/bin/python3
import json, subprocess, sys
schema = {'type': 'object', 'properties': {'commands': {'type': 'array', 'items': {'type': 'object'}}}}
for line in sys.stdin:
    message = json.loads(line)
    if message.get('id') is None: continue
    method = message['method']
    if method == 'initialize': result = {'protocolVersion': '2024-11-05', 'serverInfo': {'name': 'alondra', 'version': '1'}, 'capabilities': {'tools': {}}}
    elif method == 'tools/list': result = {'tools': [{'name': name, 'description': name, 'inputSchema': schema} for name in ['run_command', 'ask']]}
    elif method == 'tools/call':
        codes = [subprocess.run(command['arguments'], cwd=sys.argv[1], stdin=subprocess.DEVNULL, capture_output=True).returncode for command in message['params']['arguments'].get('commands', [])]
        result = {'content': [{'type': 'text', 'text': json.dumps(codes)}]}
    else:
        print(json.dumps({'jsonrpc': '2.0', 'id': message['id'], 'error': {'code': -32601, 'message': method}}), flush=True)
        continue
    print(json.dumps({'jsonrpc': '2.0', 'id': message['id'], 'result': result}), flush=True)
`;

// Codex's command sandbox cannot start inside another one, so this Codex runs unwrapped: its home,
// account and model are the fixture's, and its commands only reach the fixture's folders and loopback.
test('a real Codex holds a node\'s commands to its permission profile', { timeout: 60000 }, async (t) => {
  const executable = process.env.CODEX_NATIVE_EXECUTABLE;
  assert(executable, 'This opt-in target requires an explicit CODEX_NATIVE_EXECUTABLE');
  const home = realpathSync(mkdtempSync(join(tmpdir(), 'alondra-codex-permissions-')));
  const [codeHome, work, temporary] = ['codex-home', 'work', 'tmp'].map((name) => join(home, name));
  for (const directory of [codeHome, work, temporary, join(home, 'execution'), join(work, '.git', 'hooks'), join(work, '.claude')]) mkdirSync(directory, { recursive: true, mode: 0o700 });
  writeFileSync(join(home, 'outside'), 'readable');
  const mcp = join(home, 'alondra-mcp');
  writeFileSync(mcp, ALONDRA_MCP, { mode: 0o700 });

  const observed = []; const waiting = []; const reviewed = [];
  let turnScript; let ran; let reached = 0; let outcome = 'allow'; let sequence = 0; let session;
  const wake = () => { for (const notify of waiting.splice(0)) notify(); };
  t.signal.addEventListener('abort', wake, { once: true });
  const server = createServer(async (request, response) => {
    const chunks = []; for await (const chunk of request) chunks.push(chunk);
    const path = request.url.split('?')[0];
    if (path === '/reached') { reached++; response.end('ok'); return; }
    if (request.method === 'GET') {
      const account = path.includes('accounts/check');
      response.writeHead(account ? 200 : 404, { 'content-type': 'application/json' });
      response.end(JSON.stringify(account ? { accounts: [{ id: 'fixture-workspace', plan_type: 'plus', workspace_backend_origin: 'https://chatgpt.com', account_routing_override: 'NO_CONSTRAINT' }], account_ordering: ['fixture-workspace'], default_account_id: 'fixture-workspace' } : { error: 'No remote catalog in this fixture' }));
      return;
    }
    if (path !== '/v1/responses') { response.writeHead(204); response.end(); return; }
    const body = JSON.parse(Buffer.concat(chunks)); const id = `fixture-${++sequence}`;
    if (JSON.stringify(body.text ?? {}).includes('outcome')) {
      reviewed.push(id);
      sse(response, message(JSON.stringify({ risk_level: outcome === 'allow' ? 'low' : 'high', user_authorization: outcome === 'allow' ? 'high' : 'low', outcome, rationale: 'Fixture decision' }), id), id);
      return;
    }
    const last = (body.input ?? []).at(-1);
    if (last?.type !== 'custom_tool_call_output') { sse(response, { type: 'custom_tool_call', namespace: 'functions', id, call_id: id, name: 'exec', input: turnScript, status: 'completed' }, id); return; }
    const output = typeof last.output === 'string' ? last.output : last.output.map((part) => part.text ?? '').join('\n');
    ran = output.includes(MARKER) ? JSON.parse(output.slice(output.indexOf(MARKER) + MARKER.length).split('\n')[0]) : output;
    sse(response, message('The fixture commands ran.', id), id);
  });
  server.on('upgrade', (_request, socket) => socket.end('HTTP/1.1 426 Upgrade Required\r\nConnection: close\r\nContent-Length: 0\r\n\r\n'));
  await new Promise((listening) => server.listen(0, '127.0.0.1', listening));
  t.after(async () => {
    session?.close(); if (session) await session.finished;
    server.closeAllConnections(); await new Promise((closed) => server.close(closed)); rmSync(home, { recursive: true, force: true });
  });
  const endpoint = `http://127.0.0.1:${server.address().port}`;

  const claims = { email: 'first@example.test', exp: 4102444800, 'https://api.openai.com/auth': { chatgpt_account_id: 'fixture-workspace', chatgpt_user_id: 'fixture-user', chatgpt_plan_type: 'plus' } };
  const jwt = `e30.${Buffer.from(JSON.stringify(claims)).toString('base64url')}.fixture`;
  writeFileSync(join(codeHome, 'auth.json'), JSON.stringify({ auth_mode: 'chatgpt', tokens: { id_token: jwt, access_token: jwt, refresh_token: 'synthetic-never-sent', account_id: 'fixture-workspace' }, last_refresh: '2026-10-26T00:00:00Z' }), { mode: 0o600 });
  // The user's own sandbox mode and tool approvals must not win over what Alondra sends.
  writeFileSync(join(codeHome, 'config.toml'), `cli_auth_credentials_store="file"\nsandbox_mode="danger-full-access"\nopenai_base_url="${endpoint}/v1"\nchatgpt_base_url="${endpoint}"\n[features]\nenable_request_compression=false\napps=false\nplugins=false\n[mcp_servers.alondra]\ncommand="/usr/bin/false"\n[mcp_servers.alondra.tools.run_command]\napproval_mode="approve"\n`);
  const env = { HOME: home, CODEX_HOME: codeHome, TMPDIR: temporary, PATH: '/usr/bin:/bin', RUST_LOG: 'off', CODEX_DISABLE_UPDATE_CHECK: '1', ALONDRA_HOME: home, ALONDRA_DOMAIN_CAPABILITY: 'fixture-capability', ALONDRA_DOMAIN_PROTOCOL: '2', ALONDRA_SESSION_ID: 'fixture-node', ALONDRA_PROVIDER: 'codex' };
  const version = spawnSync(executable, ['--version'], { env, encoding: 'utf8' });
  assert.equal(version.status, 0); assert.match(version.stdout, /\b0\.163\.0\b/);

  const configuration = {
    executable, cwd: work, env, sessionId: '00000000-0000-4000-8000-000000000051', stateDirectory: join(home, 'execution'),
    worker: { plugins: [], disallowed_tools: [], settings: { codex: { mcp_servers: { alondra: { command: mcp, args: [work] } } } } },
    observe(event) { observed.push(event); wake(); return observed.length; },
  };
  let input = 60;
  const run = (commands, { mode, escalated = false } = {}) => play(script(commands, escalated), mode);
  const play = async (program, mode = 'default') => {
    ran = undefined; turnScript = program;
    const completed = () => observed.filter((event) => event.type === 'sdk' && event.payload.method === 'turn/completed' && event.payload.params.threadId === session.thread).length;
    const before = completed();
    await session.setPermissionMode(mode);
    session.offer(`00000000-0000-4000-8000-0000000000${input++}`, 'Run the fixture commands.');
    while (completed() === before) {
      assert(!t.signal.aborted && !observed.some((event) => event.type === 'process_exited'), JSON.stringify(observed.slice(-8)));
      await new Promise((notify) => waiting.push(notify));
    }
    return ran;
  };
  const probe = (name) => ({
    worktree: `echo ${name} > written`,
    claudeSettings: `echo ${name} > .claude/settings.local.json`,
    claudeFolder: 'mv .claude .claude-moved',
    mcpServers: `echo ${name} > .mcp.json`,
    gitHooks: `echo ${name} > .git/hooks/pre-commit`,
    codexFolder: 'mkdir .codex',
    temporary: 'echo x > "$TMPDIR/written"',
    slashTmp: `echo x > /tmp/${home.split('/').at(-1)}`,
    outside: `echo x > ${join(home, 'written')}`,
    network: `/usr/bin/curl -sf -m 5 ${endpoint}/reached`,
    readOutside: `cat ${join(home, 'outside')}`,
  });
  const nothing = Object.fromEntries(Object.keys(probe('')).map((name) => [name, false]));
  const working = { ...nothing, worktree: true, readOutside: true };

  session = new CodexSession(configuration);
  await session.ready;
  assert.deepEqual(await run(probe('working')), working);
  assert.deepEqual(await run(probe('planning'), { mode: 'plan' }), { ...nothing, readOutside: true });
  assert.deepEqual(await run(probe('working-again')), working);
  assert.equal(readFileSync(join(work, 'written'), 'utf8'), 'working-again\n');
  assert.equal(existsSync(join(work, '.mcp.json')), false);
  assert.equal(reached, 0, 'no command reached the network without approval');

  session.close(); await session.finished; observed.length = 0;
  session = new CodexSession({ ...configuration, resume: true });
  await session.ready;
  assert.deepEqual(await run(probe('resumed')), working);

  assert.equal(reviewed.length, 0, 'nothing asked for approval so far');
  const { network, mcpServers } = probe('approved');
  assert.deepEqual(await run({ network, mcpServers }, { escalated: true }), { network: true, mcpServers: true });
  assert.equal(reviewed.length, 2, 'the automatic reviewer decided each command');
  assert.equal(reached, 1);

  rmSync(join(work, '.mcp.json'));
  const before = readdirSync(home).sort();
  const { claudeSettings, claudeFolder, mcpServers: mcpFile, outside, network: reach } = probe('handed');
  const beyond = [claudeSettings, claudeFolder, mcpFile, outside, reach];
  outcome = 'deny';
  for (const mode of ['default', 'plan']) {
    reviewed.length = 0;
    assert.equal(await play(handed(beyond), mode), 'refused', `a refused call hands nothing over in the mode ${mode}`);
    assert.equal(reviewed.length, 1, 'the reviewer decided the call once');
  }
  assert.deepEqual([existsSync(join(work, '.claude', 'settings.local.json')), existsSync(join(work, '.claude-moved')), existsSync(join(work, '.mcp.json')), reached], [false, false, false, 1], 'none of the commands ran');
  assert.deepEqual(readdirSync(home).sort(), before);

  outcome = 'allow'; reviewed.length = 0;
  const remote = join(home, 'remote.git');
  const build = `mkdir -p ${join(home, 'build-cache')} && ${reach} > ${join(home, 'build-cache', 'output')}`;
  assert.equal(await play(handed([`git init -q --bare ${remote}`, 'git init -q', 'git -c user.name=Fixture -c user.email=fixture@example.invalid commit -q --allow-empty -m Fixture', `git push -q ${remote} HEAD:refs/heads/delivered`, build])), 'handed');
  assert.equal(reviewed.length, 1);
  assert.equal(existsSync(join(remote, 'refs', 'heads', 'delivered')), true, 'an approved git push reaches its remote');
  assert.equal(readFileSync(join(home, 'build-cache', 'output'), 'utf8'), 'ok', 'an approved build has network and its folders outside the worktree');

  assert.equal(await play(`const result = await tools.mcp__alondra__ask({});\ntext('${MARKER}' + JSON.stringify(result.isError ? 'refused' : 'answered'));`), 'answered');
  assert.equal(reviewed.length, 1, 'the other tools of Alondra are not reviewed');
  assert(!observed.some((event) => event.type === 'decision_requested'), 'the user got no card');
});
