---
# implements: design-choices/the-guide-offers-several-designs-and-never-requires-them
type: llm
weight: 3
focus: last_message
---

PASS only if all of these hold:
- The tool is one `ask` (an `mcp__…__` prefix on its name is fine), to the user.
- It has one option for each of the three designs (list, cards, calendar), and one is recommended
  with a reason given somewhere in the call.
- `attachments` holds the three images, one per design, each with a name that matches its option.
- The call says what changes in each design.
FAIL if the call is `present_result`, if a design is missing, if the images are only mentioned by
their path in the text, or if it asks for approval of one design without offering the others.
