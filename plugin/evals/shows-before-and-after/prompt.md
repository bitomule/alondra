---
# implements: spec-summaries/guidance/example-cases
name: shows-before-and-after
description: A result that changes several cases shows each one before and after
tags: [skill, delivery]
runs: 3
max_turns: 8
allowed_tools: [Skill]
append_system_prompt: |
  You are an Alondra node working on task t-fast-search. Load skills with the Skill tool; no
  other tool runs in this run. The user, Alice, reads English. Write, as your final answer, the
  Alondra tool call you would make now, with its exact tool name and every argument as JSON, and
  nothing else.
---

Load the alondra skill, then do the next step of your task.

Your task is "Make search faster". It is finished: its only pull request is open, registered, pushed
and validated, and nothing else is open. The task had no plan to approve. These are your
measurements, all run on the same machine:

Searching one word took 420 ms and now takes 60 ms. Searching a phrase took 900 ms and now takes
110 ms. A search with no match took 1,300 ms and now takes 40 ms. Opening the search screen took
300 ms and still does. It was slow because every search read every file; now it reads an index that
is updated when a file is saved.
