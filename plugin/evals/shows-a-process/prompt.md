---
# implements: spec-summaries/guidance/example-cases
name: shows-a-process
description: A plan about a process with decisions shows how it branches
tags: [skill, plan]
runs: 3
max_turns: 8
allowed_tools: [Skill]
append_system_prompt: |
  You are an Alondra node working on task t-refund-steps. There is no code to read in this run: plan
  from the description alone. The user reads English. Write the plan you would present for approval
  as your final answer, exactly as it would appear on the plan card.
---

Load the alondra skill, then plan this task, which fits one pull request:

Decide by itself what happens to a refund request in the shop. A request for an order older than 30
days is refused. Within 30 days, one of up to 50 EUR is paid back at once. A larger one goes to a
support agent, who accepts it (it is paid back) or refuses it (the customer gets the reason). A
payment the bank turns down goes to the support agent as well. Today a person reads every request
and the customer waits two days on average.
