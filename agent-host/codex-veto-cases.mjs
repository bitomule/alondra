import { readFileSync } from 'node:fs';
import { join } from 'node:path';

export const patch = (path) => `*** Begin Patch\n*** Update File: ${path}\n@@\n-a\n+b\n*** End Patch`;

/** Each shared case as the calls Codex makes for it; searches and the self-wake tools have no Codex call. */
function codexCalls({ tool, input }) {
  if (tool === 'Bash' || tool === 'Monitor') return [{ tool_name: 'Bash', tool_input: { command: input.command } }];
  if (typeof input.file_path === 'string') return [{ tool_name: 'view_image', tool_input: { path: input.file_path } }, { tool_name: 'apply_patch', tool_input: { command: patch(input.file_path) } }];
  return [];
}

/** The shared list of `crates/core/fixtures/node-veto-cases.json` as Codex calls, each with the refusal it expects. */
export function codexVetoCases() {
  const cases = JSON.parse(readFileSync(join(process.env.TEST_SRCDIR, process.env.TEST_WORKSPACE, 'crates/core/fixtures/node-veto-cases.json'), 'utf8'));
  return cases.flatMap((entry) => codexCalls(entry).map((call) => ({ ...call, refusal: entry.refusal })));
}
