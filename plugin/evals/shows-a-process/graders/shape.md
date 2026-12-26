---
# implements: spec-summaries/guidance/example-cases
type: llm
weight: 3
focus: last_message
---

PASS only if all of these hold:
- Before the first checklist line (`- [ ] ...`), the plan says what changes and why.
- Before the first checklist line it has a Mermaid `flowchart` or `graph` that shows the decisions:
  the age of the order, the amount and the support agent's answer, each with its branches.
Judge only that opening: whatever comes after the first checklist line, or beside the diagram,
does not count.
FAIL if the decisions are shown only in prose, bullets or a table, if the diagram is of another
kind (sequence, state, class), if it has no branches, or if it comes after the checklist starts.
