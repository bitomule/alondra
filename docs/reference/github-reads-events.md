# GitHub reads by events

How the daemon notices that a pull request changed without reading every pull request on a
timer. The specs under `specs/github-reads/` are the source of truth; where this page disagrees
with one, the spec wins.

## A pull request is read when something changes
<!-- section: github-reads.events-overview explains: github-reads.events -->

Every part of the daemon that needs a pull request (the PR watcher, the merger, the merge
verdicts and the details the apps show) reads one shared snapshot of it. Only one grouped read
per repository refreshes snapshots, and it happens when something changes: Alondra registers,
presents, authorizes or reopens a pull request, the daemon starts, or a rate limit ends, or
GitHub says something changed.

GitHub says it through conditional requests. For each repository the daemon lists its open pull
requests with the ETag of the last answer; a push, a comment, a review, a merge or a close
changes the listing. For a pull request whose checks are still running it also asks for the
check runs of its head the same way. GitHub does not count an answer 304 against the rate
limit, and asks clients to wait the seconds of its X-Poll-Interval header between requests, so
the daemon waits that long, or a minute when GitHub says nothing. A pull request whose checks
finished and that waits for a merge costs nothing until something changes. The listing carries the
whole repository with it, so a push to any branch changes it: that alone reads nothing, unless it
moved a branch the followed pull requests merge into.

When a pull request is merged on GitHub, the other open pull requests of its repository are read
once together, because their merge state changed. The merger decides from the snapshot and calls
GitHub only to act, and the rules of a branch (required checks, checks the account may bypass,
default branch) are asked once per repository and branch,
and after a change with their ETag, so unchanged ones cost nothing.

The hourly log line counts the calls GitHub charged and, apart, the answers 304 that cost
nothing. Webhooks through a relay would remove even those requests; they are not part of this
behaviour.
