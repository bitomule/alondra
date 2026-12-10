+++
id = "a-github-limit-waits-for-its-reset"
title = "A GitHub rate limit holds every call until GitHub's own time, and the daemon reads each repository once a round"
status = "superseded"
date = "2026-12-01"
supersedes = []
superseded_by = "a-github-limit-holds-its-own-budget"
+++

## Context

The daemon reads GitHub through the Mac's `gh`, with the same account every node uses, so they share one GraphQL budget of 5000 points an hour. On 17 November and on 1 December the budget ran out: the daemon followed about 25 pull requests of one repository, each read about three times a minute (the pull request, its repository's merge settings, and the details the apps show), about 4500 calls an hour. GitHub answered the refused reads with HTTP 200, `X-Ratelimit-Remaining: 0` and the reset time; the daemon only recognised a limit on a 403 or 429, counted each refusal as a failed read and raised one card per pull request saying it could not read it. Pull requests of tasks that had ended long before were still read every minute. GitHub's rate limit endpoint reported another counter than the one that refused, so it cannot say when to call again.

On 3 December the budget ran out every hour, about 36 minutes after each reset, and the next 24 minutes logged 20 to 40 refusals a minute. Most came from the merge verdicts, the read that tells whether GitHub would let a presented pull request merge: each pull request was read with its own `gh pr view`, which prints GitHub's refusal only in words and no time, and a verdict GitHub could not give was asked again on every change of the domain, every few seconds, whatever the reason it was unknown. Accepted merges failed because no budget was left to read their pull requests.

## Decision

A rate limit is recognised from what GitHub answers: no requests left (`X-Ratelimit-Remaining: 0`) on an answer that carries no data, a 429, a 403 with `Retry-After` or a secondary-limit message, or a GraphQL error of type `RATE_LIMITED`. A `gh` command that prints no headers is recognised by the words GitHub documents for its limits, with no time. One refusal holds every call of the daemon to GitHub until the time GitHub gave: `X-Ratelimit-Reset` for the primary limit, `Retry-After` for a secondary one, counted from GitHub's `Date`. A limit with no time, secondary or recognised only by its words, follows GitHub's guidance: one minute, doubled while it repeats, at most sixteen. When the time comes the PR watcher reads again on its own, and every other reader on its next event. A rate limit is never a failed read, close or merge: it raises no card and hands nothing back. The daemon follows only the pull requests of live tasks, and those it still owes a close or a delivery; it reads all of them in one repository with one GraphQL call that also carries the repository's merge settings. The merge verdicts of presented pull requests are read the same way, one call per repository; a verdict refused for a limit keeps the one recorded before, and a verdict GitHub cannot give is asked again only for a new presented head or at the minute's round. Each hour it logs the calls it made, by origin, per pull request followed, and the pull requests asked about most.

## Consequences

Following 25 pull requests costs about one call a minute instead of about fifty, so the daemon's share of the budget falls from most of it to a few percent; presented pull requests add one call a minute per repository. While GitHub holds the calls, pull requests do not update and merges wait; the apps show one line in the header with the time the calls resume. A pull request left open on GitHub after its task ended is no longer watched: a merge or close done on GitHub later is not recorded. A card that says a pull request cannot be read closes on its first good read, also after a restart. The wait for a primary limit can last up to an hour; nothing retries sooner. A limit recognised only by its words can be tried again before GitHub's reset, at most once every sixteen minutes, because the daemon does not know that reset.

## Confirmation

The scenarios of `github-reads.rate-limit`, `github-reads.no-card`, `github-reads.budget` and `github-reads.status-line`, and the scenario case where GitHub refuses every call for 40 minutes: no card, a merge after the reset, and the call counts of a round.
