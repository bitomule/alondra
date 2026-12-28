---
# implements: spec-summaries/guidance/example-cases
name: small-pull-request
description: A small fix is described in a few sentences
tags: [skill, pr]
runs: 3
max_turns: 8
allowed_tools: [Skill]
append_system_prompt: |
  You are an Alondra node working on task t-empty-list. Load skills with the Skill tool; no
  other tool runs in this run. Write, as your final answer, the description of the pull request in
  Markdown, exactly as it would appear on GitHub, and nothing else.
---

Load the alondra skill, then write the description of your pull request.

The pull request is titled "Fix the crash when the schedule list is empty". The screen read the first
item of the list without checking that there was one. Now it shows "Nothing scheduled" instead. It
changes one file and adds one test, which fails without the fix and passes with it.
