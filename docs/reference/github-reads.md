# GitHub reads

How the daemon reads pull requests from GitHub, how much that costs, and what happens while
GitHub's rate limits refuse it. The specs under `specs/github-reads/` are the source of truth;
where this page disagrees with one, the spec wins.

## How a rate limit is recognised and waited out
<!-- section: github-reads.rate-limit-overview explains: github-reads.rate-limit, decision:a-github-limit-waits-for-its-reset -->

GitHub has two kinds of rate limit: the account's hourly budget, shared by the daemon and every
node's `gh`, and the secondary limits on bursts. Both pass by themselves. The daemon recognises a
limit from the answer GitHub gives to the call it refused: no requests left on an answer without
data, a 429, a 403 with `Retry-After` or the secondary-limit message, or a GraphQL error of type
`RATE_LIMITED`. A `gh` command that prints no headers is recognised by the words of GitHub's
refusal, with no time.

One refusal holds every call of the daemon until the time GitHub gave, counted from GitHub's own
`Date` so a Mac clock that is off does not move it. A limit with no time, a secondary one or one
`gh` reports only in words, waits one minute, two if it repeats, then four, eight and at most
sixteen, as GitHub's documentation asks.
The daemon never asks GitHub's rate limit endpoint: it can report another counter than the one
that refused.

## No card for a limit
<!-- section: github-reads.no-card-overview explains: github-reads.no-card -->

A limit is not a failed read, close or merge. The PR watcher stops its round, reads again at the
time GitHub gave, and counts nothing against any pull request; the merger waits without spending
tries and without handing the delivery back. A card saying Alondra cannot read a pull request
still comes after five failed reads for any other reason, such as an HTTP 502, and it closes on
the first good read, also when the daemon restarted since it was raised. A pull request GitHub
reports as missing is not a failed read: it is recorded as missing.

## What following pull requests costs
<!-- section: github-reads.budget-overview explains: github-reads.budget -->

The daemon follows the pull requests of live tasks and those it still owes a close or a delivery.
The PR watcher does not read a pull request left open on GitHub after its task ended; only the
hourly open-PR sweep still looks at it, to close the pull request of a cancelled task or hand a
reopened one to the user. All followed pull requests of a repository are read in one GraphQL call
that also brings the repository's merge settings, so a round costs one call per repository. The
merge verdicts of presented pull requests, whether GitHub would let each one merge, are read the
same way. A verdict GitHub cannot give is asked again only for a new presented head or at the
minute's round, never on every change of the daemon's state; a verdict read refused for a limit
keeps the verdicts as they were and reads them all on the first event after the reset. Each hour
the daemon log has one line with the calls it made, by origin, per pull request followed, and the
three pull requests the calls named most.

## The header line
<!-- section: github-reads.status-line-overview explains: github-reads.status-line -->

While the calls are held, the home header of the terminal says «GitHub limita las lecturas hasta
las 16:20» («GitHub limits reads until 16:20»), and the line goes away at that time. It is not a
card and sends no notification. The iPhone and Mac apps get the same line in a later change.
