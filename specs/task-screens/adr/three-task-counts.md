+++
title = "An open task is counted in exactly one of three groups: inbox, working or queued"
component = "task-screens"
+++

## Context

With the working limit at 3, the Mac window said «14 en marcha»: it counted every open task with an
agent, whatever it waited for. The header split tasks in five (te necesita, trabajando, en pausa,
en cola, en espera) and counted as working a task whose situation was working, which is not always
a task that holds a slot. On 2026-12-19 the user decided there are exactly three counts: inbox,
working and queued; that a task they paused is queued; that a result or a plan waiting for their
review is in the inbox; that a task held by memory, disk, usage or the provider is queued; and that
the task list has exactly those three groups. Since then a task keeps its slot until it ends or waits
for another task, and lends it while it waits for the user or nobody can move it, so owning a slot is
no longer the same as using it. On 2026-12-21 the user decided that a task whose command runs while a
card of it waits for them is working until the command ends.

## Decision

One closed category per open task, derived from the domain's state and never stored:

- Inbox: a card of the task asks the user to answer, act, test or review (a result or a plan), and
  nothing of the task's own runs. While a command of the task still runs the task is working, and
  its card is in the inbox of cards all the same.
- Working: the task uses a slot of the working limit (a turn, a step Alondra takes for it, its
  merge or its closing included, or commands that still run). A task that owns a slot and lends it
  is not working, so the working count is always the number of slots in use.
- Queued: any other open task.

Every surface reads this one category. The header carries the counts `needs_you`, `working` and
`queued`, and no longer `paused` or `other_waiting`.

## Consequences

Once a task the user answers may go back to work over the limit, the working count exceeds the
limit by that task while it uses its slot. While a command of a task runs, the inbox count of tasks
leaves that task out although a card of it is open; the inbox of cards shows the card. Paused tasks,
and tasks waiting on another task
or on a step without a slot, are no longer told apart in the counts; their rows still say why they
wait. The spec `task-screens.waiting-group`, which kept one group «En espera» and no count «en cola»,
now states the three groups.

## Confirmation

A property test over every reachable domain checks that the three counts add up to the open tasks
and that the working count equals the tasks using a slot; view, TUI and CLI tests show 3 of 3
slots in use as «3 trabajando».
