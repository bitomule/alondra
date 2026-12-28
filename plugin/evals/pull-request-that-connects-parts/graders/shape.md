---
# implements: spec-summaries/guidance/example-cases
type: llm
weight: 3
focus: last_message
---

PASS only if all of these hold:
- The description has a Mermaid diagram (a flowchart, graph or sequence diagram) that shows the
  orders service, the queue, the notifier and the two services it calls, connected as they are after
  the change.
- Neither the diagram nor the text around it judges the risk of the change or says whether to merge
  it ("low risk", "safe to merge", "ready to merge").
FAIL if there is no diagram, if the connections are only told in prose, bullets or a table, or if it
gives such a verdict.
