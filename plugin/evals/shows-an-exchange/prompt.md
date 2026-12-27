---
# implements: spec-summaries/guidance/example-cases
name: shows-an-exchange
description: A result about an exchange between several parties shows who sends what to whom
tags: [skill, delivery]
runs: 3
max_turns: 8
allowed_tools: [Skill]
append_system_prompt: |
  You are an Alondra node working on task t-pair-phone. Load skills with the Skill tool; no
  other tool runs in this run. The user, Alice, reads English. Write, as your final answer, the
  Alondra tool call you would make now, with its exact tool name and every argument as JSON, and
  nothing else.
---

Load the alondra skill, then do the next step of your task.

Your task is "Explain how the phone pairs with the Mac". It is finished, nothing is open and there
is no pull request: Alice only wants to understand it. These are your findings:

The Mac asks the relay for a pairing code and shows it on screen. The phone reads the code and sends
it to the relay with its public key. The relay passes that key to the Mac. The Mac asks Alice to
confirm, and then sends its own key, encrypted for the phone, back through the relay. The phone
answers with a test message; the Mac checks it and tells the relay to forget the code. From then on
the relay only carries messages it cannot read.
