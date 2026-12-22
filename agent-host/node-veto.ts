// implements: node-veto
import type { HookCallback } from '@anthropic-ai/claude-agent-sdk/core';

/**
 * What a node, its subagents and the orchestrator may never run, whatever an allow rule or the
 * permission mode says. Only the hosts keep these rules, so the daemon adopts no host of a release
 * before them (`oldest_host_release`). Every host answers the cases in `node-veto-cases.json`.
 */
export const USER_COMMANDS_REFUSAL = 'Nodes cannot run `alondra answer`, `send`, `device` or `orchestrator`: they act as the user. Use your Alondra MCP tools (ask, present_result) instead.';
export const WRITABLE_DATABASE_REFUSAL = "Open Alondra's databases with `sqlite3 -readonly`: writing to them with sqlite3 skips the rules the daemon keeps its tasks and cards consistent with.";
export const SIGNING_KEY_REFUSAL = "Nodes cannot touch the user's signing key.";
export const APP_DATA_REFUSAL = "Nodes do not read other apps' data in ~/Library/Containers or ~/Library/Group Containers: macOS asks the user for permission every time.";
export const WALK_REFUSAL = "Do not search or measure the whole disk or home folder: walking it makes macOS ask the user to let Alondra read other apps' data. Search your worktree or the exact folder (node_modules, Bazel's output base), find a file by name with `mdfind`, and check free space with `df`.";

const USER_KEY_FILE = 'tui-key.pem';
const USER_ONLY_COMMANDS = ['answer', 'send', 'device', 'orchestrator'];
const APP_DATA = ['Library/Containers', 'Library/Group Containers'];

export function refusal(tool: string | undefined, input: unknown): string | undefined {
  if (tool === undefined) return undefined;
  const field = (key: string): string => {
    const value = typeof input === 'object' && input !== null ? (input as Record<string, unknown>)[key] : undefined;
    return typeof value === 'string' ? value : '';
  };
  if (tool === 'Bash' || tool === 'Monitor') return commandRefusal(field('command'));
  const paths = ['file_path', 'path', 'pattern', 'notebook_path'].map(field);
  if (paths.some(touchesKey)) return SIGNING_KEY_REFUSAL;
  const patternRoot = tool === 'Glob' ? literalDirectory(field('pattern')) : '';
  if ([...paths, patternRoot].some(readsAppData)) return APP_DATA_REFUSAL;
  const searches = tool === 'Grep' || tool === 'Glob';
  return searches && [field('path'), patternRoot].some(isWalkRoot) ? WALK_REFUSAL : undefined;
}

/** The PreToolUse callback the Claude host registers: a refused call is denied before it runs. */
export const nodeVeto: HookCallback = async (input) => {
  if (input.hook_event_name !== 'PreToolUse') return {};
  const reason = refusal(input.tool_name, input.tool_input);
  return reason === undefined ? {} : { hookSpecificOutput: { hookEventName: 'PreToolUse', permissionDecision: 'deny', permissionDecisionReason: reason } };
};

function commandRefusal(command: string): string | undefined {
  const words = command.split(/[\s;&|()`]/u).filter((word) => word.length > 0);
  // Global flags such as --no-input may come before the command.
  const runsUserCommand = words.some((word, at) => (word === 'alondra' || word.endsWith('/alondra'))
    && USER_ONLY_COMMANDS.includes(words.slice(at + 1).find((next) => !next.startsWith('-')) ?? ''));
  if (runsUserCommand) return USER_COMMANDS_REFUSAL;
  const opensHomeDatabase = words.some((word) => word === 'sqlite3' || word.endsWith('/sqlite3'))
    && words.some((word) => word.includes('.alondra/'))
    && !words.some((word) => word === '-readonly' || word === '--readonly' || word.includes('mode=ro'));
  if (opensHomeDatabase) return WRITABLE_DATABASE_REFUSAL;
  if (touchesKey(command)) return SIGNING_KEY_REFUSAL;
  const commands = simpleCommands(command);
  if (commands.flat().some(readsAppData)) return APP_DATA_REFUSAL;
  return commands.some(walksDiskOrHome) ? WALK_REFUSAL : undefined;
}

function touchesKey(text: string): boolean {
  return text.includes(USER_KEY_FILE) || (text.includes('Application Support') && text.toLowerCase().includes('alondra'));
}

/** The words of each simple command, without quotes or escapes: `~/Library/'Group Containers'` is one word. */
function simpleCommands(command: string): string[][] {
  const commands: string[][] = [];
  let words: string[] = [];
  let word = '';
  let quote: string | undefined;
  const chars = Array.from(command);
  for (let at = 0; at < chars.length; at++) {
    const c = chars[at]!;
    if (quote !== undefined && c === quote) quote = undefined;
    else if (c === '\\' && (quote === undefined || quote === '"')) word += chars[++at] ?? '';
    else if (quote !== undefined) word += c;
    else if (c === "'" || c === '"') quote = c;
    else if (/\s/u.test(c) || ';&|()`<>'.includes(c)) {
      if (word.length > 0) { words.push(word); word = ''; }
      const endsCommand = c === '\n' || !(/\s/u.test(c) || c === '<' || c === '>');
      if (endsCommand && words.length > 0) { commands.push(words); words = []; }
    } else word += c;
  }
  if (word.length > 0) words.push(word);
  if (words.length > 0) commands.push(words);
  return commands;
}

/** A recursive search or size of `/`, the home folder, everything in it or its whole Library. */
function walksDiskOrHome(words: string[]): boolean {
  return words.some((word, at) => {
    const args = words.slice(at + 1);
    const shortFlag = (letters: string) => args.some((arg) => arg.startsWith('-') && !arg.startsWith('--') && [...letters].some((letter) => arg.includes(letter)));
    const program = word.split('/').at(-1) ?? word;
    const recursive = ['find', 'bfs', 'fd', 'du', 'rg', 'tree'].includes(program)
      || (program === 'grep' && (shortFlag('rR') || args.some((arg) => arg.startsWith('--recursive') || arg.startsWith('--dereference-recursive'))))
      || (program === 'ls' && shortFlag('R'));
    return recursive && args.some(isWalkRoot);
  });
}

const trimTrailingSlashes = (path: string) => path.replace(/\/+$/, '');

function isWalkRoot(path: string): boolean {
  if (path.length === 0) return false;
  const trimmed = trimTrailingSlashes(path);
  if (['', '/Users', '/System/Volumes/Data', '/*'].includes(trimmed)) return true;
  const rest = homeRelative(trimmed);
  return rest !== undefined && (rest === '' || rest === 'Library' || (!rest.includes('/') && /[*?[]/.test(rest)));
}

function readsAppData(path: string): boolean {
  const rest = homeRelative(trimTrailingSlashes(path));
  return rest !== undefined && APP_DATA.some((dir) => rest.startsWith(dir) && (rest.length === dir.length || rest[dir.length] === '/'));
}

/** The path after the home folder, empty for the home folder itself. */
function homeRelative(path: string): string | undefined {
  for (const home of ['~', '$HOME', '${HOME}']) {
    if (!path.startsWith(home)) continue;
    const rest = path.slice(home.length);
    if (rest === '') return '';
    return rest.startsWith('/') ? rest.slice(1) : undefined;
  }
  if (!path.startsWith('/Users/')) return undefined;
  const inUsers = path.slice('/Users/'.length);
  const slash = inUsers.indexOf('/');
  const [user, rest] = slash === -1 ? [inUsers, ''] : [inUsers.slice(0, slash), inUsers.slice(slash + 1)];
  return user !== '' && user !== 'Shared' ? rest : undefined;
}

/** The folder a glob pattern starts from: `/Users/x/**\/a.ts` starts from `/Users/x`. */
function literalDirectory(pattern: string): string {
  const wildcard = pattern.search(/[*?[{]/);
  if (wildcard === -1) return '';
  const end = pattern.slice(0, wildcard).lastIndexOf('/');
  return end === 0 ? '/' : end > 0 ? pattern.slice(0, end) : '';
}
