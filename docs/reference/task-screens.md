# The task screens

The list of tasks, the header's counts and the detail of one task, built once for the TUI, the
iPhone and the Mac. The specs under `specs/task-screens/` are the source of truth; where this page
disagrees with one, the spec wins.

## What the task screens may reach
<!-- section: task-screens.boundary-overview explains: task-screens.boundary -->

The screens are built from the domain's state and what the daemon reads live, and depend on no
other component with specs.

## Inbox, working and queued
<!-- section: task-screens.waiting-group-overview explains: task-screens.waiting-group, decision:three-task-counts -->

Every open task is in one of three groups, and every surface counts it there. «Bandeja» holds the
tasks that wait for the user with nothing of their own running: a question, an action, a test, or a
result or plan to review. «Trabajando» holds the tasks that use a slot of the working limit, so with
3 of 3 slots in use it says 3; a task that is closing and still has its slot is one of them, and so
is a task whose command still runs while a card of it waits for the user. That card is in the inbox
of cards from the start, and the task moves to «Bandeja» when the command ends. A task that lends its
slot while it waits is not working. «En cola» holds the rest: tasks waiting for a slot, memory, disk,
a usage limit, the provider, another task or a step, and tasks the user paused. Each row still says
what it waits for, and when new starts are held the queued group says why.

## Groups of several tasks
<!-- section: task-screens.request-groups-overview explains: task-screens.request-groups -->

A request with several tasks shows them under one row with the request's title. That row is a
heading: it opens no detail, so its title never disagrees with one, and in the TUI the selection
skips it. A group whose tasks are hidden shows them when opened. A group that ended counts its
tasks by how they ended, «2 hechas · 6 canceladas», instead of «8 de 8».

## The detail names things by their title
<!-- section: task-screens.detail-overview explains: task-screens.detail-without-internal-ids, decision:task-screens-name-things-by-title -->

The detail shows no folder, no line saying the node closed as it should, no branch and no commit
hash. A task another task's cancel reason names is shown by its title in quotes; an id that names
no task is left as written. The branch stays in the pull request's own view.

## One model line
<!-- section: task-screens.model-line-overview explains: task-screens.model-line -->

The options of a task have one line «Modelo»: the model in use by its name and exact version, and
the effort in the reader's language, such as «Opus 5.6 · alto». Before a task runs it is the name it
was launched with, such as «Opus»: the version is known once the node runs. In a task that goes in
stages, each execution also says the version it ran on.
Who chose it, the model asked for, a pending change and the router's reason are not shown.
The one exception is a task that runs on another account because the provider it asked for could
not take it, whichever provider that is: its options also have a line «Motivo» with the state of
that provider's accounts and the account it runs on, such as «Codex desactivado: va en Claude 2»
or «Claude sin margen, vuelve en 2 d: va en Codex 1».

## Pull requests in the detail
<!-- section: task-screens.pull-request-rows-overview explains: task-screens.pull-request-rows -->

Each pull request is a row «PR #693 · title» with a badge that holds the state its own view
shows (Mergeado, Cerrado, Borrador, Listo para merge…). Before its title is read from its host, the
row reads «PR #693». The section «Solicitudes de cambios» lists only the pull requests of the task
itself. The pull requests of the tasks it is stacked with, in merge order, are in a separate collapsed
section «Solicitudes de cambios relacionadas», and each row names the task that owns it as its subtitle.

## Past times
<!-- section: task-screens.pause-time-overview explains: task-screens.pause-time -->

A past time reads in local time and in the reader's language: «a las 09:15» today, «ayer a las
22:10», «el viernes a las 18:34» within the last week and «el 20 nov a las 08:00» before that. It
is used where a task says when it was paused and since when the provider's service is down.

## Work in the background
<!-- section: task-screens.background-words-overview explains: task-screens.background-words -->

What a node runs in the background is listed with Alondra's words in the reader's language: a
command is «Comando» and the badge counts «subagentes» and «comandos». A subagent shows its own
description and its model, not the raw name of its kind. The description and the command are shown
as the agent wrote them.

## The executions of a task
<!-- section: task-screens.run-list-overview explains: task-screens.run-list, decision:a-screen-treats-every-provider-alike -->

The detail of a task that goes in stages lists its latest executions, each with its model, the provider it ran on and its cost. Every line names the provider, Claude included, and adds the account when the execution ran on a named one.
