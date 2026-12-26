# Signing in to an MCP server from a card

How Connect on the card of a task that waits for an MCP server reaches the Claude that signs in.

## A node woken to sign in keeps its host
<!-- section: mcp-sign-in.woken-host-overview explains: mcp-sign-in.woken-host -->

A remote MCP server with OAuth is signed in to by Claude Code itself: Alondra asks a node's Claude
to open the sign-in, hands the user the provider's page, and the provider sends the browser back to
`http://localhost:<port>/callback`. That port is a listener Claude opens on loopback inside its own
process, and Claude waits up to five minutes for the browser there. It answers the browser with its
own page, "Authentication successful" or "Authentication failed".

A node that rests closes its host after two minutes, and a node that already rests with its host
closed takes it back to open the sign-in. Closing that host also closes Claude's listener, so a
user who took more than two minutes at the provider came back to a page that did not load. The host
now stays open while its Claude opens the sign-in and while its listener listens, for at most six
minutes, and the node rests as usual once the listener closed. The answer Claude gives to open the
sign-in is read as soon as it comes, even though the node took no input.

## Connect while Claude is still opening the sign-in
<!-- section: mcp-sign-in.connect-while-opening-overview explains: mcp-sign-in.connect-while-opening -->

A node that rested starts its host and resumes its session before its Claude can open a sign-in,
which may outlast one reply: the apps give up on a reply after 20 s over a direct or an iroh
connection. Connect waits up to 12 s for Claude. When Claude has not answered yet, it says that
Claude is still opening the sign-in, and the next Connect waits for that same sign-in instead of
asking Claude for another. The Mac and iPhone apps and the TUI ask again by themselves, up to
12 times, so one press opens the browser. On another device the browser still comes back to a page
that does not load: the user pastes its address, which reaches Claude's listener on the Mac.

## Naming the server a node waits for
<!-- section: mcp-sign-in.server-names-overview explains: mcp-sign-in.server-names -->

A node waits for an MCP server by the name Claude Code lists it with: a server of the user's
configuration such as `linear`, or a claude.ai connector such as `claude.ai Linear`. Claude lists
its servers when the node's session starts, a few seconds before the claude.ai connectors connect,
so a connector can be missing from what Alondra heard. When a node waits for a server Alondra has
not heard of, Alondra asks the node's Claude for its servers once, for at most 10 seconds, and looks
again before it refuses. The name in a server's tools (`claude_ai_Linear` in
`mcp__claude_ai_Linear__*`) stands for the server too.

Claude Code leaves a claude.ai connector out of its list when a server of the user's own
configuration reaches the same address. The refusal then lists the servers Claude has and says so,
so the node waits for the one Claude really uses.

## Waiting for a connected server whose calls fail
<!-- section: mcp-sign-in.failing-calls-overview explains: mcp-sign-in.failing-calls, decision:node-reports-failing-calls -->

Claude Code calls a server connected once its connection opens, whatever its calls answer. A server
signed in with an account that lost access stays connected while every call fails, and a node that
waited for it used to be refused with "it is connected", so the user never got a card to sign in
with another account.

Alondra still makes no call of its own. The node that saw the calls fail waits for the server with
`failing`, the error they answered, on one line of at most 240 characters. Alondra accepts that
wait although the server is connected. The card says which server it is, a claude.ai connector or a
server of the user's Claude Code configuration, the error, and for a connector the Claude account it
belongs to. Connect on a server Claude signs in to forgets that sign-in first, so the new one can use
another account; the other nodes that use the server connect it again. Connect on a connector opens
claude.ai, where the account is changed, and Reconnect then has every waiting task try its calls
again. A report that the server is still connected does not end such a wait: it ends when the
server connects again after needing a sign-in, with Reconnect, or when the user goes on without it.
