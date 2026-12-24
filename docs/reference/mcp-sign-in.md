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
