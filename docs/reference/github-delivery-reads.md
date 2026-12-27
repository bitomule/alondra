# GitHub reads of a delivery

What Alondra asks GitHub when a node presents its final result. The specs under
`specs/github-reads/` are the source of truth; where this page disagrees with one, the spec wins.

## A delivery reads its pull requests once
<!-- section: github-reads.delivery-reads-overview explains: github-reads.delivery-reads -->

A final result is judged on what GitHub says of the task's open pull requests at that moment.
Alondra asks for all of it in one grouped read per repository, the same read the PR watcher, the
merger and the apps share, and every check of the delivery takes its part from that answer: the
state and commit of each pull request, its base branch, whether it merges, whether it is a draft,
its description, which its captures are checked against, and the repository's default branch. The
rules of a base branch are asked once per delivery too, and only when GitHub blocks the merge.

The answer lasts one presentation. Nothing read before the node presented counts, and presenting
again reads GitHub anew. A check asks again on its own when the answer does not settle it: the read
failed, GitHub was still computing whether the pull request merges, or something changed in the
repository since.

The commits of the delivery are read while GitHub is asked whether the pull requests merge. A
refusal of the merge check still comes first, and then nothing of the commits is recorded.
