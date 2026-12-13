+++
id = "a-github-limit-holds-its-own-budget"
title = "A GitHub rate limit holds the calls of its own budget until GitHub's time, and the daemon reads each repository once a round"
status = "accepted"
date = "2026-12-09"
supersedes = ["a-github-limit-waits-for-its-reset"]
superseded_by = ""
+++

## Context

The daemon reads GitHub through the Mac's `gh`, with the same account every node uses. Decision `a-github-limit-waits-for-its-reset` (1 December) made the daemon recognise GitHub's rate limits, wait for the time GitHub gives instead of raising cards, and read each repository's pull requests in one GraphQL call. It held every call of the daemon on any refusal.

On 9 December a node presented a final result with its pull request four times in seventy seconds and every time it was refused because GitHub "did not report the pull request". The first refusal was a real GraphQL limit that `gh pr view` reported only in words, so the daemon held every call for its guessed minute; the next two never reached GitHub. Then a REST read of a branch's merge rules hit the REST budget, whose reset was 858 seconds away, and the daemon held every call for those 858 seconds, GraphQL included: the fourth refusal never reached GitHub either, although the GraphQL budget had points left. GitHub keeps separate primary budgets for the REST API (`core`), the GraphQL API and search, names the one each answer counted against in `X-Ratelimit-Resource`, and shares only its secondary limits between REST and GraphQL ("Rate limits for the REST API" and "Rate limits and query limits for the GraphQL API", docs.github.com).

## Decision

Everything in `a-github-limit-waits-for-its-reset` holds, except what one refusal holds. A primary limit holds the calls of the budget it counted against until the time GitHub gave: the budget `X-Ratelimit-Resource` names, or, for a `gh` that prints no headers, the budget of the command that was refused (`gh api graphql` and the `gh pr`, `gh repo` and `gh issue` commands are GraphQL, `gh api` on a REST path is REST, `gh search` is search). Calls of the other budgets go on. A secondary limit holds every call, as before. The read of one pull request a delivery makes is the same GraphQL read the PR watcher makes, with GitHub's headers, so it learns the reset GitHub gives instead of guessing a minute. A delivery refused because GitHub's limit holds the read says so, with the time GitHub reads again, and never that GitHub did not report the pull request.

## Consequences

A REST limit, which the merge rules of a branch can spend, no longer stops the PR watcher, the PR details or a delivery, and a GraphQL limit no longer stops REST reads. Each budget is still waited out to its reset, never retried sooner. The header line of the apps keeps showing when reads resume: it follows the GraphQL budget, the one every read of a pull request uses. A node told that GitHub's limit holds its delivery knows when to present again; waking it at that time is a separate change.

## Confirmation

The scenarios of `github-reads.rate-limit` (`budgets-held-apart` and `one-pull-request-read-gives-the-reset` among them), `github-reads.no-card` (`delivery-refused-names-the-reset`), `github-reads.budget` and `github-reads.status-line`, and the scenario case where GitHub refuses every call for 40 minutes.
