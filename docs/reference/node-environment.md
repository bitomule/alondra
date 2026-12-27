# The environment of a node

Which variables a node starts with, and what the commands of a Codex node may change. The specs
under `specs/node-environment/` are the source of truth; where this page disagrees with one, the
spec wins.

## The account of a node
<!-- section: node-environment.account-overview explains: node-environment.account -->

A node starts with a small environment that already carries the account Alondra selected for it. On
top of it come the variables its MCP servers name, in your configuration or the repository's, and
the ones you list in `node_environment`, each with the value the daemon has.

Those variables only add. A value the node already has stays as it is, and a variable that picks or
signs in an account of the node's own provider is never taken from them, whoever names it: for a
Codex node that includes `OPENAI_API_KEY`, so an MCP server of that node does not get it from the
daemon. Another provider's variables do reach the node, because an MCP server may need them and they
do not change its account: a Claude node still gets `OPENAI_API_KEY` when one of its servers names
it.

## What a Codex node's commands may change
<!-- section: node-environment.codex-permissions-overview explains: node-environment.codex-permissions -->

A Codex node runs its commands under a permission profile that Alondra sends with its conversation.
They write in the node's worktree and nowhere else, temporary folders included, and have no network.
Inside the worktree, the files that configure its agents are read-only: `.claude/` and `.mcp.json`,
besides `.git`, `.codex` and `.agents`, which Codex already protects. While the node plans, its
commands write nothing.

A command that needs more asks for it, and Codex's automatic reviewer decides. An approved command
runs without those limits.

The commands a node hands to Alondra with `run_command`, and the tests it has Alondra run with
`spec_run`, run without those limits too: builds and `git push` need the network and folders outside
the worktree. The same reviewer decides each of those calls before Alondra gets it, also while the
node plans. A refused call starts nothing, and the node reads why. The reviewer judges the command,
not all the code it runs: an approved build can write where the node cannot.

When your organization manages Codex and lists the permission profiles it allows, and Alondra's is
not among them, the node keeps Codex's sandbox settings instead: the same limits, except that
`.claude/` and `.mcp.json` can be written.
