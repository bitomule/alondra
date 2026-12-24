# The environment of a node

Which variables a node starts with. The specs under `specs/node-environment/` are the source of
truth; where this page disagrees with one, the spec wins.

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
