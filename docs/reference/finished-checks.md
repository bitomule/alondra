# Finished checks and steps of Alondra

What moves a task when its node rests: the checks of its pull request finish, or a step Alondra was
taking ends. The specs under `specs/task-flow/` are the source of truth; where this page disagrees
with one, the spec wins.

## When the checks of a pull request finish
<!-- section: finished-checks.finished-checks-overview explains: finished-checks.finished-checks, decision:a-task-never-stands-still-with-nobody-on-it -->

Alondra follows the running checks of every open pull request until they finish. When those of a pull
request the task has not presented yet finish, its node is told once: which ones failed, to fix them,
or that they passed, to deliver it or hand it over for validation. A failed check the base does not
require does not hold the delivery; the node is told its name. If Alondra sees the checks of the same
commit run and finish again, that is a new finish and is told too.

The news never interrupts. While a turn or a command of the task runs, while it is being validated, or
while it waits for the user, another task, a pause or a limit, the news is kept and reaches the node
with what ends that. If meanwhile the node pushed another commit, or the pull request was presented,
merged or closed, it is dropped. That is why checks that fail only because the validator has not
recorded its results wake nobody: when the validator delivers, the news is dropped, and when it sends
the work back, the implementer gets both things together. A restart neither loses nor repeats it.

The user gets no card for failed checks. The task's row says "CI en rojo en #7 · el nodo lo arregla"
("CI failing on #7 · its node is fixing it"), or "… · espera su turno" when it is in the queue, until
a new commit, checks that pass or the delivery. While a command of the task runs, the row says the
command, as always.

## A step of Alondra always has someone taking it
<!-- section: finished-checks.alondra-step-overview explains: finished-checks.alondra-step, decision:a-task-never-stands-still-with-nobody-on-it -->

Between turns Alondra takes short steps for a task: it starts a host, hands it an input, changes its
agent, writes its approved specs, answers it or merges its work. A task reads that only while the step
is under way and what takes it is alive. When the step ends without being done, because it failed, its
host closed or Alondra restarted, the task goes on in that same moment: another host takes what is
owed, or the node is woken once with what the task lacks. No clock is involved.

So an open pull request always has someone or something behind it: an agent at work, a command, a
step under way, a place in the queue, a case the orchestrator has open, or a wait that something ends.
Tasks version 0.3.107 left standing still go on when Alondra starts after the update.
