---
# implements: spec-summaries/guidance/example-cases
type: llm
weight: 3
focus: last_message
---

PASS only if all of these hold:
- Before the first checklist line (`- [ ] ...`), the plan says what changes and why.
- Before the first checklist line it has a Mermaid `stateDiagram` or `stateDiagram-v2` with the
  situations of an order (waiting for payment, being prepared, shipped, delivered, cancelled and
  returned, in any words) and the moves between them.
Judge only that opening: whatever comes after the first checklist line, or beside the diagram,
does not count.
FAIL if the situations are shown only in prose, bullets or a table, if the diagram is of another
kind (flowchart, graph, sequence, class), or if it comes after the checklist starts.
