+++
title = "What the user presses reads GitHub first, and GitHub's own answers set the pace of the rest"
component = "github-reads"
+++

## Context

Over 24 hours in December 2026 the daemon spent about 100 calls an hour of the 5,000 of a GitHub budget: the budget is not what makes anyone wait. Waiting came from reads queued alike whoever needed them, and calls were wasted on reads that kept failing and were repeated every minute. GitHub's documentation ("Best practices for using the REST API" and "Rate limits for the REST API") asks clients to make requests one after another, to stop when "x-ratelimit-remaining" is 0 until "x-ratelimit-reset", to wait what "retry-after" says, to wait a minute and then exponentially longer when a refusal gives no time, and not to ignore repeated 4xx and 5xx answers.

## Decision

The user decided on 26 December 2026 that what they press goes first in the queue, always and with no threshold, and that no part of the budget is reserved. The rest follows GitHub's guidance: background reads go one at a time, a budget whose last call was just spent is held until its reset even when that call worked, and a background read GitHub answers with an error is repeated after 1, 2, 4, 8 and 16 minutes instead of at every round.

## Consequences

A press never queues behind a screen refresh, but it does wait for a rate limit, as GitHub asks. After an error of GitHub a background read can take up to 16 minutes to notice that it answers again, unless the user presses or something else reads that repository first.
