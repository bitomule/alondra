# A pull request registered again

## A pull request registered again
<!-- section: task-flow.replaced-pr-record-overview explains: task-flow.replaced-pr-record -->

A pull request Alondra only knew by its address can end up unreadable: its branch moved to a new
head, a read found another branch there and called the address reused. When the task then
registers the same pull request at its new head, the new record stands for it and the unreadable
one leaves the task's pull requests. A delivery of the task's open pull requests therefore carries
only the new record, instead of being refused because of the old one. Nothing is changed on GitHub.
