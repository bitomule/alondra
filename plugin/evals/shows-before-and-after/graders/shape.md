---
# implements: spec-summaries/guidance/example-cases
type: llm
weight: 3
focus: last_message
---

PASS only if all of these hold:
- The tool is `present_result` (an `mcp__...__` prefix is fine) with `is_final` true.
- It has a `summary` with a headline, a why and `blocks`.
- One of those blocks has the kind `before_after`, or is a `table` with a column for before and
  another for after, with a row for each kind of search and its two times.
FAIL if there is no `summary`, if the times are compared only in text or only in `content`, or if
the only blocks are diagrams or text.
