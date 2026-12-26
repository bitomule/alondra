# The rules of what an agent changes

How an agent learns which specs apply to the code it has just changed.

## What the notice says
<!-- section: edit-notice.content-overview explains: edit-notice.content, decision:the-daemon-tells-an-agent-the-rules-once -->

The first time an agent changes a part of a project whose specs Probata reads, Alondra shows it a
short text: the titles of that part's rules, the decisions they rest on, how many checks the change
re-opens and how to ask for more. A part is a component of the specs. The text is never longer than
4 KB. In a part with hundreds of rules, the ones the file says it implements or tests go first and
the text says how many are left out.

## Who gets it
<!-- section: edit-notice.once-overview explains: edit-notice.once -->

The agent of a task and each of its subagents get it once per part, since a subagent does not see
what the main agent read. When a conversation is compacted the agent may have lost it, so it comes
again with the next change of that part. Pausing or resuming a session does not repeat it.

## Which changes count
<!-- section: edit-notice.changes-overview explains: edit-notice.changes -->

Changes made with the edit tool and with shell commands count, also when the command fails or commits
what it changed. What a rebase brings from others does not. The specs are the ones of the checkout
the file is in. A project without specs that Probata reads gets nothing.

## It never holds an agent back
<!-- section: edit-notice.never-holds-overview explains: edit-notice.never-holds -->

The change always stands. If the text is not ready in 3 seconds the agent goes on, the log says so
and the text comes with its next change of the same part. If it cannot be made, the log says why.

## How it reaches each provider
<!-- section: edit-notice.providers-overview explains: edit-notice.providers, decision:antigravity-keeps-the-users-own-folder-untouched -->

Claude and Codex read it together with the outcome of the change. Antigravity reads it before its
next step, through a hook in the folder Alondra keeps for the account. The account of the system uses
the user's own folder, which Alondra does not change: there it comes with the agent's next message.

## Asking for the detail
<!-- section: edit-notice.detail-overview explains: edit-notice.detail -->

An agent calls `spec_rules` with a file or a rule and gets every rule with its steps and state, the
decisions with their text and the checks a change re-opens. Long answers come in pages.

## Comparing tasks with and without it
<!-- section: edit-notice.record-overview explains: edit-notice.record -->

Alondra keeps which notices each task got, so its cost and the share of its steps that only look at
files can be compared with those of earlier tasks.
