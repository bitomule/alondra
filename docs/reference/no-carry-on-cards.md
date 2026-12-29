# Cards that only ask to go on

## When only going on makes sense
<!-- section: node-stall.no-carry-on-cards-overview explains: node-stall.no-carry-on-cards, decision:no-card-only-asks-to-go-on -->

Alondra never asks the user to press "Carry on". When a session closes in the middle of the work
(the service restarts, an update replaces the daemon, a host dies), the same session is resumed and
told it was cut off. When a turn ends with an error, the node is woken with the error's code, as an
empty turn is. When Claude Code stops waiting for a decision the node asked the user for, the node
is told to go on, and asks again if it still needs the answer.

When going on by itself already failed (the resumed session closed again before it finished a
turn, no host could resume it, or turns kept failing past the three wakes), the case goes to the
orchestrator as a stopped node, with what happened. Past the limit of stall cases the task waits
for the user on the card of a node that stopped. Work after the merge follows the same path, and
the case quotes the work the node said it would do.

A card that asks how a task goes on stays only when the user stopped it or must fix something
outside Alondra first. Cards of the old kinds stored by earlier versions still answer as before.
