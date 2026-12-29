+++
title = "An Antigravity account whose agy does not run Alondra's tools holds its task and takes no more nodes"
component = "antigravity-nodes"
+++

## Context

A node delivers through Alondra's MCP tools. An organisation's admin controls can keep `agy` from
starting a local MCP server that a session names. The node then cannot deliver, and every turn ends
without a result.

## Decision

The user decided on 2026-11-27: when a node's `agy` does not start Alondra's tools, the task stops on
a card that says this Antigravity account does not let nodes use Alondra's tools. It is not retried
by itself, and the account takes no more nodes until the user fixes it and tries again.

The user decided on 2026-12-25 that the card offers to try again on the same account or to move the
task to another Antigravity account that can take it. A node never falls back to Alondra's
command-line tool.

The typed signal is a notice: Alondra's own MCP server, `alondra mcp-node`, tells the daemon when
`agy` starts it, and the daemon keeps it with that execution. A turn whose model answered and that
ends without it means the tools are blocked.

## Consequences

It rests on an assumption no real `agy` has confirmed: that `agy` starts the MCP servers a session
names before its first turn ends, and not only when the model calls a tool. The documentation says
that an MCP server that connects has its tools' schemas written down, and that connecting can take
minutes. If a server starts later, its notice lifts the hold without the user.

## Confirmation

`antigravity.nodes`, in its scenarios about blocked tools, on a fake `agy` that starts the MCP
servers of its session, starts them late or never starts them.
