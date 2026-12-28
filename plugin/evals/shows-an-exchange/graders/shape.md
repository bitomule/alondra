---
# implements: spec-summaries/guidance/example-cases
type: llm
weight: 3
focus: last_message
---

PASS only if all of these hold:
- The tool is `present_result` (an `mcp__...__` prefix is fine) with `is_final` true.
- It has a `summary` with a headline, a why and `blocks`.
- One of those blocks has the kind `mermaid` and its text starts with `sequenceDiagram`, with the
  phone, the relay and the Mac as participants and their messages in the order of the findings.
FAIL if there is no `summary`, if the exchange is shown only in text, a table or a before and after,
or if the diagram is of another kind (flowchart, graph, state, class).
