---
# implements: spec-summaries/guidance/example-cases
name: shows-the-states
description: A plan about the states of something shows them and what moves between them
tags: [skill, plan]
runs: 3
max_turns: 8
allowed_tools: [Skill]
append_system_prompt: |
  You are an Alondra node working on task t-order-life. There is no code to read in this run: plan
  from the description alone. The user reads English. Write the plan you would present for approval
  as your final answer, exactly as it would appear on the plan card.
---

Load the alondra skill, then plan this task, which fits one pull request:

Give every order of the shop one clear situation at a time. A new order is waiting for payment. Once
paid it is being prepared, then shipped, then delivered. It can be cancelled while it waits for
payment or is being prepared, never later. A delivered order can be returned for 14 days. A
cancelled or returned order never changes again. Today four yes/no fields say it, and some orders
are both cancelled and shipped.
