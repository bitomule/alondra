# A delivery whose work is merged

What happens to a task once the pull requests of its delivery are merged and its node still has
work. The specs under `specs/task-flow/` are the source of truth; where this page disagrees with
one, the spec wins.

## A merged delivery is never left unseen
<!-- section: task-flow.merged-delivery-overview explains: task-flow.merged-delivery, decision:a-merged-delivery-is-never-left-unseen -->

Once every pull request a delivery names is merged, the task either ends, as the close of a task
whose work is merged describes, or waits on one thing the user can see: the work its node declared
for after the merge, a validator of its round, the user on a card the inbox shows, or room on the
machine.

Work after the merge sometimes needs a pull request of its own, such as a version bump. When the
node registers one, the task goes back to work: it is running again and its node owes that pull
request. If its turn ends without presenting it, Alondra wakes the node with the pull request it
has not presented. Once the node presents it, the user gets a delivery card naming it, like any
other delivery.

A node of a task without stages that opens its own round of validation with ready_for_validation
owes its results like a validator: a turn that ends with none recorded wakes it to record them and
deliver, or to end the round with end_validation.

A task in review always has a delivery card the inbox shows. A task an older version left in review
with nothing the inbox shows is set right when the daemon starts: it goes back to work and its
node is woken once with what it lacks. Starting twice wakes it once. If it stops again, the stop is
counted like any other. Nothing runs on a timer.
