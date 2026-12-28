---
# implements: spec-summaries/guidance/example-cases
name: pull-request-that-connects-parts
description: A pull request that changes how components connect explains it with a diagram
tags: [skill, pr]
runs: 3
max_turns: 8
allowed_tools: [Skill]
append_system_prompt: |
  You are an Alondra node working on task t-notify-queue. Load skills with the Skill tool; no
  other tool runs in this run. Write, as your final answer, the description of the pull request in
  Markdown, exactly as it would appear on GitHub, and nothing else.
---

Load the alondra skill, then write the description of your pull request.

The pull request is titled "Send notifications through a queue". Until now the orders service called
the email service and the phone notification service directly, and an order failed when either was
down. Now the orders service writes an event to a queue; a new notifier service reads the queue and
calls the email service and the phone notification service, retrying each one on its own. The orders
service no longer knows either of them. It adds 3 tests: an order placed while email is down
succeeds, the notifier retries, and an event read twice sends one email. All pass, and the first one
fails without the change.
