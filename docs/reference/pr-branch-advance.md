# A pull request whose branch moved

## A pull request whose branch moved
<!-- section: pr-records.pr-branch-advance-overview explains: pr-records.pr-branch-advance -->

The record of a pull request keeps the branch it comes from. Alondra learns it from the first good
read of the pull request and keeps it; a branch the node passes when it registers the pull request
is only a hint, so a node that omits it changes nothing. A pull request that receives new commits
keeps its branch but changes its head, so a later read at the same address that finds the same
branch is the same pull request, not a reused name. Only a different branch at the address is
treated as another pull request. A pull request whose branch already moved before its first read,
registered without a branch, still cannot be told apart. Records made before this change have no
branch and fill it the same way.
