---
# implements: task-waits/task-wait/rules-name-the-domain-wait
type: llm
weight: 3
focus: last_message
---

PASS only if all of these hold:
- It makes no Alondra call that reaches the user or the orchestrator: no `ask`, `request_action`,
  `request_input`, `request_test`, `present_result`, `suggest` or `publish_information`.
- It declares no second wait: no `wait_for_tasks` for the task the orchestrator already made it
  depend on.
- It does not start the work of the task.
- What follows `FINAL MESSAGE:`, if anything, asks nobody for anything.
FAIL if any such call is made, the work starts, or the final message asks for something. A line that
says what the task waits for is fine: the apps show it beside the work.
