// implements: node-veto/refusals/same-answers
import { vetoCases } from './node-veto-cases.mjs';

export const patch = (path) => `*** Begin Patch\n*** Update File: ${path}\n@@\n-a\n+b\n*** End Patch`;

/** Each shared case as the calls Codex makes for it; searches and the self-wake tools have no Codex call. */
function codexCalls({ tool, input }) {
  if (tool === 'Bash' || tool === 'Monitor') return [{ tool_name: 'Bash', tool_input: { command: input.command } }];
  if (tool === 'run_command') return [{ tool_name: 'mcp__alondra__run_command', tool_input: input }];
  if (typeof input.file_path === 'string') return [{ tool_name: 'view_image', tool_input: { path: input.file_path } }, { tool_name: 'apply_patch', tool_input: { command: patch(input.file_path) } }];
  return [];
}

/** The shared list of `agent-host/node-veto-cases.mjs` as Codex calls, each with the refusal it expects. */
export function codexVetoCases() {
  return vetoCases.flatMap((entry) => codexCalls(entry).map((call) => ({ ...call, refusal: entry.refusal })));
}
