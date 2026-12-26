# Merging while GitHub makes up its mind

What happens when the user presses merge and GitHub has not said whether the pull request can merge,
and which reads go first. The specs under `specs/github-reads/` are the source of truth; where this
page disagrees with one, the spec wins.

## Pressing merge is an order
<!-- section: github-reads.merge-order-overview explains: github-reads.merge-order -->

After every push to a base branch GitHub works out again whether each open pull request can merge,
and does not say when it has finished. A press on merge does not depend on that: Alondra keeps the
order at the head the user saw, asks GitHub at once and merges when GitHub says it can. The order
survives a restart, and two presses make one merge. If GitHub finds a conflict, the pull request
goes back to its node, as with any accepted merge. When the last answer was that something blocks
the merge, such as a missing review, the press asks GitHub again before it is refused.

## Asking again after a merge
<!-- section: github-reads.settling-overview explains: github-reads.settling -->

While GitHub has not answered for a delivered pull request that waits for a merge, Alondra asks
again after 2, 4, 8, 16 and 30 seconds, one grouped read of the repository each time, and stops as
soon as GitHub answers. After the five questions only a change in the repository or a press asks
again; an order already given is asked about once a minute.

## Which reads go first
<!-- section: github-reads.pace-overview explains: github-reads.pace -->

What the user pressed always reads GitHub first, however many calls are left. The background work
that keeps screens up to date reads one call at a time. When GitHub answers one of its reads with an
error, it is asked again after 1, 2, 4, 8 and 16 minutes instead of at every round; a press asks at
once. Parts of the daemon that need the same read at the same moment share one call. A rate limit
holds a press too, until the time GitHub gives.
