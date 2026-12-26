// implements: edit-notice/providers
//! What each provider's hooks tell the daemon an agent changed, and how the notice it answers
//! reaches the agent. A notice that cannot be had is logged and the call goes on without it.
import { mkdirSync, readFileSync, renameSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { HookCallbackMatcher } from '@anthropic-ai/claude-agent-sdk/core';
import { hookCommand, patchPaths } from './codex-veto.js';

export const EDIT_NOTICE_HOOK_ARGUMENT = '--edit-notice-hook';
/** A little over the daemon's own limit, which is the one that answers a slow notice. */
const LIMIT_MS = 3500;
export const HOOK_TIMEOUT_SECONDS = 10;
const DEFAULT_PORT = 47800;
const CLAUDE_EDIT_TOOLS = ['Edit', 'Write', 'MultiEdit', 'NotebookEdit'];

type Environment = Record<string, string | undefined>;
type Json = Record<string, unknown>;
export type NoticeAsk = { cwd: string; agent?: string; later?: boolean } & ({ event: 'started' | 'ran' | 'compacted' | 'collect' } | { event: 'edited'; files: string[] });

const object = (value: unknown): Json => value !== null && typeof value === 'object' && !Array.isArray(value) ? value as Json : {};
const text = (value: unknown): string | undefined => typeof value === 'string' && value.length > 0 ? value : undefined;

function port(env: Environment): number {
  if (env.ALONDRA_PORT) return Number(env.ALONDRA_PORT);
  try {
    const set = /^\s*port\s*=\s*(\d+)/mu.exec(readFileSync(join(env.ALONDRA_HOME ?? '', 'config.toml'), 'utf8'));
    return set ? Number(set[1]) : DEFAULT_PORT;
  } catch { return DEFAULT_PORT; }
}

/** Whether `env` is that of a node's session: no other one gets a notice. */
export function noticeSession(env: Environment): boolean {
  return !!env.ALONDRA_DOMAIN_CAPABILITY && !!env.ALONDRA_SESSION_ID && env.ALONDRA_ORCHESTRATOR !== '1';
}

export async function askNotice(env: Environment, ask: NoticeAsk, limit = LIMIT_MS): Promise<string | undefined> {
  if (!noticeSession(env)) return undefined;
  try {
    const answer = await fetch(`http://127.0.0.1:${port(env)}/agents/edit-notice`, {
      method: 'POST',
      headers: { authorization: `Bearer ${env.ALONDRA_DOMAIN_CAPABILITY}`, 'content-type': 'application/json' },
      body: JSON.stringify(ask),
      signal: AbortSignal.timeout(limit),
    });
    if (!answer.ok) throw new Error(`the daemon answered ${answer.status}`);
    return text(object(await answer.json()).notice);
  } catch (error) {
    const about = ask.event === 'edited' ? ask.files.join(', ') : ask.cwd;
    const reason = error instanceof Error ? error.message : String(error);
    process.stderr.write(`edit notice: session ${env.ALONDRA_SESSION_ID} file ${about}: the daemon did not answer: ${reason}\n`);
    return undefined;
  }
}

/** The hooks of a Claude node's session. */
export function claudeNoticeHooks(env: Environment, cwd: string): Record<'PostToolUse' | 'PostToolUseFailure' | 'PreCompact', HookCallbackMatcher[]> {
  const after: HookCallbackMatcher = {
    matcher: [...CLAUDE_EDIT_TOOLS, 'Bash'].join('|'),
    hooks: [async (input) => {
      const call = object(input);
      const event = text(call.hook_event_name);
      const tool = text(call.tool_name);
      const about = { cwd: text(call.cwd) ?? cwd, ...(text(call.agent_id) && { agent: text(call.agent_id) }) };
      const file = text(object(call.tool_input).file_path) ?? text(object(call.tool_input).notebook_path);
      if (tool !== 'Bash' && (event !== 'PostToolUse' || file === undefined)) return {};
      const notice = await askNotice(env, tool === 'Bash' ? { ...about, event: 'ran' } : { ...about, event: 'edited', files: [file!] });
      return notice === undefined ? {} : { hookSpecificOutput: { hookEventName: event as 'PostToolUse', additionalContext: notice } };
    }],
  };
  return {
    PostToolUse: [after],
    PostToolUseFailure: [{ ...after, matcher: 'Bash' }],
    PreCompact: [{ hooks: [async (input) => {
      const call = object(input);
      await askNotice(env, { event: 'compacted', cwd: text(call.cwd) ?? cwd, ...(text(call.agent_id) && { agent: text(call.agent_id) }) });
      return {};
    }] }],
  };
}

/** What the hook prints for the input Codex writes to its stdin after a tool call or a compaction. */
export async function codexNoticeAnswer(stdin: string, env: Environment): Promise<string> {
  let call: Json;
  try { call = object(JSON.parse(stdin)); } catch { return ''; }
  const cwd = text(call.cwd);
  if (cwd === undefined) return '';
  const about = { cwd, ...(text(call.agent_id) && { agent: text(call.agent_id) }) };
  if (call.hook_event_name === 'PostCompact') {
    await askNotice(env, { ...about, event: 'compacted' });
    return '';
  }
  if (call.hook_event_name !== 'PostToolUse') return '';
  let notice: string | undefined;
  if (call.tool_name === 'Bash') notice = await askNotice(env, { ...about, event: 'ran' });
  else if (call.tool_name === 'apply_patch') {
    const files = patchPaths(text(object(call.tool_input).command) ?? '');
    if (files.length) notice = await askNotice(env, { ...about, event: 'edited', files });
  }
  return notice === undefined ? '' : JSON.stringify({ hookSpecificOutput: { hookEventName: 'PostToolUse', additionalContext: notice } });
}

/** What an Antigravity tool call changed, by the tool's name and arguments. */
export function antigravityChange(tool: string | undefined, args: Json, cwd: string): NoticeAsk | undefined {
  const about = { cwd: text(args.Cwd) ?? cwd, later: true };
  if (tool === 'run_command') return { ...about, event: 'ran' };
  if (tool === 'write_file' || tool === 'edit_file' || tool === 'write_to_file' || tool === 'replace_file_content') {
    const file = text(args.Path) ?? text(args.TargetFile) ?? text(args.AbsolutePath);
    return file === undefined ? undefined : { ...about, event: 'edited', files: [file] };
  }
  return undefined;
}

/** What the Antigravity hook prints: after a tool it only reports the change; before a model request it adds the notice. */
export async function antigravityNoticeAnswer(stdin: string, env: Environment): Promise<string> {
  let call: Json;
  try { call = object(JSON.parse(stdin)); } catch { return '{}'; }
  const cwd = text(call.cwd) ?? text(Array.isArray(call.workspacePaths) ? call.workspacePaths[0] : undefined);
  if (cwd === undefined || !noticeSession(env)) return '{}';
  if (call.hookEventName === 'PostToolUse') {
    const tool = object(call.toolCall);
    const change = antigravityChange(text(tool.name), object(tool.args), cwd);
    if (change && !(change.event === 'edited' && text(call.error))) await askNotice(env, change);
    return '{}';
  }
  if (call.hookEventName !== 'PreInvocation') return '{}';
  const notice = await askNotice(env, { event: 'collect', cwd });
  return JSON.stringify(notice === undefined ? {} : { injectSteps: [{ systemMessage: { systemMessage: notice } }] });
}

const HOOK_NAME = 'alondra-edit-notice';

/**
 * Writes Alondra's hook into an account folder Alondra keeps, next to any hook already there. The
 * user's own folder is never one of them.
 */
export function installAntigravityHook(folder: string, argv: readonly string[]): void {
  const directory = join(folder, 'config');
  const path = join(directory, 'hooks.json');
  let kept: Json = {};
  try { kept = object(JSON.parse(readFileSync(path, 'utf8'))); }
  catch (error) { if ((error as NodeJS.ErrnoException).code !== 'ENOENT') throw error; }
  const command = { type: 'command', command: hookCommand(argv), timeout: HOOK_TIMEOUT_SECONDS };
  kept[HOOK_NAME] = { PostToolUse: [{ matcher: '*', hooks: [command] }], PreInvocation: [command] };
  mkdirSync(directory, { recursive: true, mode: 0o700 });
  const written = `${path}.${process.pid}`;
  writeFileSync(written, `${JSON.stringify(kept, null, 2)}\n`, { mode: 0o600 });
  renameSync(written, path);
}
