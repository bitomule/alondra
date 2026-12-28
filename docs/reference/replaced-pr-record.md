# A pull request registered again

## A pull request registered again
<!-- section: pr-records.replaced-pr-record-overview explains: pr-records.replaced-pr-record -->

A pull request Alondra only knew by its address can end up unreadable: its branch moved to a new
head, a read found another branch there and called the address reused. When the task then
registers the same pull request at its new head, the new record stands for it and the unreadable
one leaves the task's pull requests. A delivery of the task's open pull requests therefore carries
only the new record, instead of being refused because of the old one. Nothing is changed on GitHub.

The second record does not always come from a registration: Alondra adds on its own the open pull
request it finds for a task, and tasks already stored may hold both. So the rule does not depend
on how the pair came to be: once a live task holds a record of an address that GitHub confirmed,
an open record of the same task and address that cannot be checked and that GitHub never
identified leaves the task. The node is told, so a delivery that was refused is presented again,
and a delivery still waiting for the user that carried the old record goes back to the node. A
record GitHub once identified as a different pull request is not the same one, and a closed or
merged record blocks nothing: both stay. So does a record whose address a confirmed one took
after its repository was renamed into it, because that is a different pull request that only
shares the name now.
