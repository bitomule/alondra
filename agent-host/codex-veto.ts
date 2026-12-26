// implements: edit-notice/providers
import { isAbsolute, resolve } from 'node:path';
import { refusal } from './node-veto.js';

/** The argument that makes the Codex host answer one PreToolUse hook call instead of hosting a session. */
export const NODE_VETO_HOOK_ARGUMENT = '--node-veto-hook';

/**
 * The veto's answer for a call as Codex hands it to a PreToolUse hook. Codex names every shell
 * call `Bash` with its command, `apply_patch` carries the patch text and `view_image` a path.
 * Not covered: what a running command reads through `write_stdin`, and web searches.
 */
export function codexRefusal(tool: unknown, input: unknown, cwd?: string): string | undefined {
  if (typeof tool !== 'string') return undefined;
  const fields = typeof input === 'object' && input !== null ? input as Record<string, unknown> : {};
  const absolute = (path: string) => isAbsolute(path) || cwd === undefined || path.startsWith('~') || path.startsWith('$') ? path : resolve(cwd, path);
  if (tool === 'Bash') {
    const command = Array.isArray(fields.command) ? fields.command.join(' ') : fields.command;
    return refusal('Bash', { command });
  }
  if (tool === 'apply_patch') {
    const patch = typeof fields.command === 'string' ? fields.command : '';
    for (const path of patchPaths(patch)) {
      const reason = refusal('Write', { file_path: absolute(path) });
      if (reason !== undefined) return reason;
    }
    return undefined;
  }
  if (tool === 'view_image') return typeof fields.path === 'string' ? refusal('Read', { file_path: absolute(fields.path) }) : undefined;
  return refusal(tool, input);
}

export function patchPaths(patch: string): string[] {
  return patch.split('\n').flatMap((line) => {
    const named = /^\*\*\* (?:Add File|Update File|Delete File|Move to): (.+)$/u.exec(line.trimEnd());
    return named ? [named[1]!.trim()] : [];
  });
}

/** What the hook prints for the hook input Codex writes to its stdin: a denial, or nothing to let the call go on. */
export function codexHookAnswer(stdin: string): string {
  try {
    const call = JSON.parse(stdin) as Record<string, unknown>;
    if (call.hook_event_name !== 'PreToolUse') return '';
    const reason = codexRefusal(call.tool_name, call.tool_input, typeof call.cwd === 'string' ? call.cwd : undefined);
    return reason === undefined ? '' : JSON.stringify({ hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: 'deny', permissionDecisionReason: reason } });
  } catch {
    return '';
  }
}

/** The shell command Codex runs for the hook: Codex hands a hook's command to `sh -c`. */
export function hookCommand(argv: readonly string[]): string {
  return argv.map((word) => `'${word.replaceAll("'", `'\\''`)}'`).join(' ');
}
