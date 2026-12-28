+++
title = "A connected MCP server is known to fail only from the node that saw its calls fail"
component = "mcp-sign-in"
+++

## Context

Claude Code reports an MCP server connected once its connection opens and its tools are listed. A
server signed in with an account that lost access stays connected while every call answers an
error, so a task whose node waited for it was refused with "it is connected" and the card that lets
the user sign in with another account never appeared. Other tools that manage MCP servers (T3 Code,
Orca, Codex, Claude Code itself) keep to the same states and leave the failure to the person at the
terminal; gateways such as ToolHive send `ping` only, which a server without access still answers.
Alondra could call a tool marked read-only on its own, but the MCP specification says those marks are
hints a server may not honour, and such a call can fail for reasons other than the account.

## Decision

Alondra keeps to the states Claude Code reports and makes no call of its own to any MCP server. The
node, which made the calls, says that they fail when it waits for the server, with the error they
answered. Alondra accepts that wait although the server is connected, shows the error on the card,
and ends it when the server connects again after the user's Connect or Reconnect, or when the user
goes on without it. Connect on that card signs out of the server first, so the new sign-in can use
another account.

## Consequences

No call Alondra makes can have an effect on the server or fail for its own reasons. A failure is seen
only after a node met it, never earlier. The error a node reports is shown to the user as it wrote
it, on one line of at most 240 characters. Connect revokes the sign-in every node shares, and the
other nodes that use the server connect it again.

## Confirmation

`mcp-sign-in.failing-calls` and `mcp-sign-in.server-names`.
