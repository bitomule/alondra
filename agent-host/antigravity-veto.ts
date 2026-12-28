// implements: antigravity-permissions
import { isAbsolute, resolve } from 'node:path';
import { refusal } from './node-veto.js';

const COMMAND_KEYS = ['CommandLine', 'command_line', 'commandLine', 'command'];
const READ_PATH_KEYS = ['AbsolutePath', 'absolute_path', 'Path', 'File', 'DirectoryPath'];
const WRITE_PATH_KEYS = ['TargetFile', 'target_file'];

/**
 * The veto's answer for a tool call agy asks permission for. agy carries a call's arguments in
 * `rawInput`, and in `args` too: a command under `CommandLine`, the path a call reads under
 * `AbsolutePath` and the file it writes under `TargetFile`, with the other spellings agy versions
 * use. A tool of an MCP server goes under `ToolName` with its `Arguments`. Any other call is checked by its name. A call agy runs without asking never reaches it.
 */
export function antigravityRefusal(toolCall: unknown, cwd?: string): string | undefined {
  const call = fields(toolCall);
  const inputs = [fields(call.rawInput), fields(call.args)];
  const values = (keys: string[]) => inputs.flatMap((input) => keys.flatMap((key) => typeof input[key] === 'string' ? [input[key] as string] : []));
  const absolute = (path: string) => isAbsolute(path) || cwd === undefined || path.startsWith('~') || path.startsWith('$') ? path : resolve(cwd, path);
  for (const command of values(COMMAND_KEYS)) {
    const reason = refusal('Bash', { command });
    if (reason !== undefined) return reason;
  }
  for (const path of values(READ_PATH_KEYS)) {
    const reason = refusal('Read', { file_path: absolute(path) });
    if (reason !== undefined) return reason;
  }
  for (const path of values(WRITE_PATH_KEYS)) {
    const reason = refusal('Write', { file_path: absolute(path) });
    if (reason !== undefined) return reason;
  }
  for (const input of inputs) {
    const reason = typeof input.ToolName === 'string' ? refusal(input.ToolName, toolArguments(input.Arguments)) : undefined;
    if (reason !== undefined) return reason;
  }
  return typeof call.name === 'string' ? refusal(call.name, call.rawInput) : undefined;
}

/** An MCP call's arguments, which agy may carry as the text of their JSON. */
function toolArguments(value: unknown): unknown {
  if (typeof value !== 'string') return value;
  try { return JSON.parse(value); } catch { return undefined; }
}

function fields(value: unknown): Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value) ? value as Record<string, unknown> : {};
}
