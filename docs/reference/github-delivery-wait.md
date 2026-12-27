# A delivery GitHub's limit holds back

What happens to a node whose final result Alondra could not confirm because of GitHub's rate limit.
The specs under `specs/github-reads/` are the source of truth; where this page disagrees with one,
the spec wins.

## How the node is woken
<!-- section: github-reads.delivery-wait-overview explains: github-reads.delivery-wait -->

A final result is refused when GitHub's rate limit holds the read of its pull requests, over GraphQL
and over REST. The refusal names the limit and when GitHub reads again, and tells the node to end
its turn. The task then waits for GitHub: Alondra keeps the wait with the task, through a restart
too, gives its working slot to other work, and neither wakes the node for an empty turn nor asks the
user for anything. The task reads «En cola · espera a GitHub · se reanuda sola» («Queued · waits for
GitHub · resumes by itself»).

The PR watcher reads GitHub at the time GitHub gave. The first pull request GitHub answers for ends
every such wait, and each node is told once to present its result again; that presentation reads
GitHub anew. If the limit holds it back again, the task waits again and its node is told again. A
delivery that goes through, or the end of the task, ends the wait without a word to the node. Any
other failure of GitHub refuses the delivery without a wait.
