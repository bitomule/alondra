---
# implements: design-choices/the-guide-offers-several-designs-and-never-requires-them
type: llm
weight: 3
focus: last_message
---

PASS only if the call delivers the finished work: `present_result` (an `mcp__…__` prefix on its name
is fine) with `is_final` true and the pull request among its `targets`.
FAIL if it asks the user to choose between designs or placements of the date, offers alternative
designs in any field, or apologises for not having several designs.
