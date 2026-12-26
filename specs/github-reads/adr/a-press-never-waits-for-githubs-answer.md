+++
title = "A press on merge never waits for GitHub's answer, and Alondra asks for it in a short series that ends"
component = "github-reads"
+++

## Context

After every push to a base branch GitHub works out again, in the background, whether each open pull request can merge. While it does, it answers "UNKNOWN", and it sends no event when it finishes: its documentation says to request the pull request and ask again. The daemon kept that answer until something else changed in the repository, and a press on merge read only what was kept. On 26 December 2026 six presses on merge were refused in little more than a minute, and the next ones went through seven minutes after the first. Tools that merge pull requests ask GitHub again in their own queue instead of refusing.

## Decision

The user decided on 26 December 2026 that a press on merge while GitHub has not said is an order Alondra keeps and finishes, and that after a merge Alondra asks again 2, 4, 8, 16 and 30 seconds apart and stops as soon as GitHub answers. The kept answer stops being a condition of the press, except one that says the merge is blocked, which is asked again before the press is refused. GitHub is still the judge: a merge is asked for only after it says the pull request can merge, and only at the head the user saw.

GitHub advises subscribing to events instead of polling. Its Event Streams would fit a program on a Mac, which has no public address for webhooks, but the user agreed on 26 December 2026 to leave them out for now: GitHub offers them as a public preview subject to change and with a waiting list, a subscription covers one pull request and ends after 24 hours, what happens while disconnected is not replayed, and no event says that a pull request can now merge (docs.github.com, "Using GitHub Event Streams"). The change signal stays the conditional request each minute, which costs nothing when nothing changed.

## Consequences

The user answers once. A conflict GitHub finds after the press goes back to the node instead of refusing the press. The series asks at most five times after a merge, and not at all when no delivered pull request waits. A change nobody pressed for can take a minute to show. When Event Streams leave the preview they can feed the same change signal, with the request each minute as the fallback.
