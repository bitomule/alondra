// implements: node-veto
import type { HookCallback } from '@anthropic-ai/claude-agent-sdk/core';

/**
 * What a node, its subagents and the orchestrator may never run, whatever an allow rule or the
 * permission mode says. Only the hosts keep these rules, so the daemon adopts no host of a release
 * before them (`oldest_host_release`). Every host answers the cases in `node-veto-cases.mjs`.
 */
export const USER_COMMANDS_REFUSAL = 'Agents do not answer cards, send messages, manage devices or restart the orchestrator from the terminal: they act as the user. Use your Alondra tools (ask, present_result) instead.';
export const INSTALLED_PROGRAM_REFUSAL = 'Agents do not run the installed Alondra programs: use your Alondra tools. spec_validate says what is left to validate, spec_run runs the pending tests, record_validation records a judgment, spec_rules and spec_view read the specs, open_cards and task_context show your task, and the orchestrator has tasks_in_progress, node and machine. The program built from your worktree, under bazel-bin, does run.';
export const WRITABLE_DATABASE_REFUSAL = "Open Alondra's databases with `sqlite3 -readonly`: writing to them with sqlite3 skips the rules the daemon keeps its tasks and cards consistent with.";
export const SIGNING_KEY_REFUSAL = "Nodes cannot touch the user's signing key.";
export const APP_DATA_REFUSAL = "Nodes do not read other apps' data in ~/Library/Containers or ~/Library/Group Containers: macOS asks the user for permission every time.";
export const WALK_REFUSAL = "Do not search or measure the whole disk or home folder: walking it makes macOS ask the user to let Alondra read other apps' data. Search your worktree or the exact folder (node_modules, Bazel's output base), find a file by name with `mdfind`, and check free space with `df`.";

const USER_KEY_FILE = 'tui-key.pem';
const USER_ONLY_COMMANDS = ['answer', 'send', 'device', 'orchestrator'];
const ALONDRA_PROGRAMS = ['alondra', 'alondra-spec'];
const BUILD_FOLDERS = ['bazel-bin', 'bazel-out', '.scratch', '$SANDBOX_DIR', '${SANDBOX_DIR}'];
const SHELLS = ['sh', 'bash', 'zsh', 'dash', 'ksh'];
const SHELL_KEYWORDS = ['if', 'then', 'elif', 'else', 'while', 'until', 'do', '!', '{'];
/** The programs that run the one they are given, each with its options that take a value apart. */
const WRAPPERS: Record<string, string[]> = {
  env: ['-u', '--unset', '-C', '--chdir', '-P'], sudo: ['-u', '-g', '-h', '-p', '-C', '-D'], nohup: [], time: ['-o', '-f'], exec: ['-a'], command: [], builtin: [],
  nice: ['-n'], timeout: ['-k', '--kill-after', '-s', '--signal'], gtimeout: ['-k', '--kill-after', '-s', '--signal'], caffeinate: ['-t', '-w'],
  xargs: ['-n', '-P', '-I', '-J', '-L', '-s', '-E', '-R', '-d', '-a'], stdbuf: ['-i', '-o', '-e'], setsid: [], watch: ['-n', '--interval'], arch: [],
};
const FIND_ACTIONS = ['-exec', '-execdir', '-ok', '-okdir'];
const APP_DATA = ['Library/Containers', 'Library/Group Containers'];

export function refusal(tool: string | undefined, input: unknown): string | undefined {
  if (tool === undefined) return undefined;
  const field = (key: string): string => {
    const value = typeof input === 'object' && input !== null ? (input as Record<string, unknown>)[key] : undefined;
    return typeof value === 'string' ? value : '';
  };
  if (tool === 'Bash' || tool === 'Monitor') return commandRefusal(field('command'));
  if (isRunCommand(tool)) return handedOver(input).map(handedCommandRefusal).find((reason) => reason !== undefined);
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

/** Alondra's run_command, under the name each provider gives a tool of an MCP server. */
function isRunCommand(tool: string): boolean {
  return tool === 'run_command' || /^mcp_.*_run_command$/u.test(tool);
}

/** The words of each command a run_command call hands to Alondra. */
function handedOver(input: unknown): string[][] {
  const commands = typeof input === 'object' && input !== null ? (input as Record<string, unknown>).commands : undefined;
  if (!Array.isArray(commands)) return [];
  return commands.map((command: unknown) => {
    const words = typeof command === 'object' && command !== null ? (command as Record<string, unknown>).arguments : undefined;
    return Array.isArray(words) ? words.filter((word): word is string => typeof word === 'string') : [];
  });
}

function handedCommandRefusal(words: string[]): string | undefined {
  if (actsAsUser(words.join(' '))) return USER_COMMANDS_REFUSAL;
  return runsInstalledProgram(words) ? INSTALLED_PROGRAM_REFUSAL : undefined;
}

function shellWords(command: string): string[] {
  return command.split(/[\s;&|()`]/u).filter((word) => word.length > 0);
}

/** Global flags such as --no-input, or Bazel's `--`, may come before the command. */
function actsAsUser(command: string): boolean {
  const words = shellWords(command);
  return words.some((word, at) => /(?:^|[/:])alondra$/u.test(word)
    && USER_ONLY_COMMANDS.includes(words.slice(at + 1).find((next) => !next.startsWith('-')) ?? ''));
}

function scriptRunsInstalledProgram(script: string): boolean {
  const { text, bodies } = withoutHeredocs(script);
  const substitutions: string[] = [];
  return simpleCommands(text, substitutions).some(runsInstalledProgram) || [...substitutions, ...bodies].some(scriptRunsInstalledProgram);
}

/** Whether the program these words run, itself or through a shell or a wrapper, is the installed alondra. */
function runsInstalledProgram(words: string[]): boolean {
  let at = 0;
  for (;;) {
    while (at < words.length && (SHELL_KEYWORDS.includes(words[at]!) || isAssignment(words[at]!))) at++;
    const word = words[at];
    if (word === undefined) return false;
    const program = programName(word);
    const rest = words.slice(at + 1);
    if (ALONDRA_PROGRAMS.includes(program)) return !word.split('/').some((folder) => BUILD_FOLDERS.includes(folder));
    if (SHELLS.includes(program)) {
      const flag = rest.findIndex((arg) => /^-[a-z]*c[a-z]*$/u.test(arg));
      const script = flag === -1 ? undefined : rest.slice(flag + 1).find((arg) => !arg.startsWith('-'));
      return script !== undefined && scriptRunsInstalledProgram(script);
    }
    if (program === 'eval') return scriptRunsInstalledProgram(rest.join(' '));
    if (program === 'find') return rest.some((arg, action) => FIND_ACTIONS.includes(arg) && runsInstalledProgram(rest.slice(action + 1)));
    const valued = Object.hasOwn(WRAPPERS, program) ? WRAPPERS[program] : undefined;
    if (valued === undefined) return false;
    if (program === 'command' && /^-[a-z]*[vV]/u.test(rest[0] ?? '')) return false;
    at++;
    while (at < words.length && (words[at]!.startsWith('-') || isAssignment(words[at]!))) at += valued.includes(words[at]!) ? 2 : 1;
    if (program === 'timeout' || program === 'gtimeout') at++;
  }
}

const programName = (word: string) => word.split('/').at(-1) ?? word;
const isAssignment = (word: string) => /^[A-Za-z_]\w*\+?=/u.test(word);

/** The script without the text of its heredocs, and the bodies that run: those a shell reads, and the substitutions of an unquoted one. */
function withoutHeredocs(script: string): { text: string; bodies: string[] } {
  const bodies: string[] = [];
  const kept: string[] = [];
  const lines = script.split('\n');
  for (let at = 0; at < lines.length; at++) {
    const line = lines[at]!;
    kept.push(line);
    for (const [, dash, quote, mark] of line.matchAll(/(?<!<)<<(-?)\s*(['"\\]?)(\w+)/gu)) {
      const body: string[] = [];
      while (++at < lines.length && (dash ? lines[at]!.replace(/^\t+/u, '') : lines[at]) !== mark) body.push(lines[at]!);
      const text = body.join('\n');
      if (simpleCommands(line).some((words) => words.some((word) => SHELLS.includes(programName(word))))) bodies.push(text);
      else if (!quote) simpleCommands(`"${text.replaceAll('"', ' ')}"`, bodies);
    }
  }
  return { text: kept.join('\n'), bodies };
}

function commandRefusal(command: string): string | undefined {
  const words = shellWords(command);
  if (actsAsUser(command)) return USER_COMMANDS_REFUSAL;
  if (scriptRunsInstalledProgram(command)) return INSTALLED_PROGRAM_REFUSAL;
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

/**
 * The words of each simple command, without quotes or escapes: `~/Library/'Group Containers'` is one
 * word. With `substitutions`, comments are left out and the scripts a double-quoted text runs, `$(…)`
 * or in backticks, are added to it.
 */
function simpleCommands(command: string, substitutions?: string[]): string[][] {
  const commands: string[][] = [];
  let words: string[] = [];
  let word = '';
  let quote: string | undefined;
  const chars = Array.from(command);
  for (let at = 0; at < chars.length; at++) {
    const c = chars[at]!;
    if (quote === '"' && substitutions !== undefined) {
      const inner = substitution(chars, at);
      if (inner !== undefined) { substitutions.push(inner); word += c; at += Array.from(inner).length + (c === '`' ? 1 : 2); continue; }
    }
    if (quote !== undefined && c === quote) quote = undefined;
    else if (c === '\\' && (quote === undefined || quote === '"')) word += chars[++at] ?? '';
    else if (quote !== undefined) word += c;
    else if (c === "'" || c === '"') quote = c;
    else if (c === '#' && word.length === 0 && substitutions !== undefined) { while (at + 1 < chars.length && chars[at + 1] !== '\n') at++; }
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

/** The script of the `$(…)` or the backticks that start at `at`. */
function substitution(chars: string[], at: number): string | undefined {
  if (chars[at] === '`') {
    const end = chars.indexOf('`', at + 1);
    return end === -1 ? undefined : chars.slice(at + 1, end).join('');
  }
  if (chars[at] !== '$' || chars[at + 1] !== '(') return undefined;
  let depth = 0;
  for (let end = at + 1; end < chars.length; end++) {
    if (chars[end] === '(') depth++;
    else if (chars[end] === ')' && --depth === 0) return chars.slice(at + 2, end).join('');
  }
  return undefined;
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
