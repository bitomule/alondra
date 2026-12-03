# The rest of the repository

How the files no component owns yet are validated, and how a pull request is checked. The specs
under `specs/legacy/` are the source of truth; where this page disagrees with one, the spec wins.

## What the rest owns and depends on
<!-- section: legacy.boundary-overview explains: legacy.boundary, decision:one-component-owns-the-rest -->

The component `legacy` owns every file of the repository that no other component owns. It has no
`owns` patterns: as other components are carved out of it, it shrinks without changing. It names no
dependency, because the owner of the rest already depends on every other component. Only generated
files are ignored: the lock files. `Cargo.toml` and `version.bzl` are part of the
rest, so a version bump runs its suite like any other change.

## One suite runs every test
<!-- section: legacy.all-tests-overview explains: legacy.all-tests, decision:the-rest-runs-every-test -->

The suite `all-tests` is `bazelisk test //...`: every test of the repository, and every target
built along the way. No target is named or left out by hand. A test that must not run there, because
it needs a real machine, an account or a release, carries the tag `manual` in its BUILD file. The
tests tagged `manual` are kept in a list beside the test that checks it, so a new one shows up in the
pull request that tags it.

## The pull request check
<!-- section: legacy.pull-request-check-overview explains: legacy.pull-request-check, decision:ci-builds-the-spec-validator-from-the-pull-request -->

GitHub requires one job, `CI`, before a pull request merges into main. It builds `alondra-spec` with
bazelisk and the `ci` configuration from the pull request's own tree, at the Rust version the
repository's Bazel configuration pins, and runs `alondra-spec validate`.
That command runs no test and writes nothing: it passes only when every suite and judgment the specs
list is recorded as valid for the tree. Nothing of musts is downloaded or run. The job reads the
repository and nothing else: no secret, no publication.

## GitHub's API limit
<!-- section: legacy.github-api-limit-overview explains: legacy.github-api-limit -->

GitHub gives the signed-in account 5,000 GraphQL points an hour, and 5,000 REST requests apart from
them. Alondra reads the open pull requests of its tasks every 60 seconds; pull requests no task
holds are not read. Each round asks GitHub for the open pull requests of a repository together,
up to 50 in one GraphQL query, which costs one point however many of them it holds. The watcher, the
details of the cards and the merge verdicts share a read made in the last 30 seconds; when a read
the watcher takes from another round would change what Alondra knows of a pull request (a new
head, a merge, a close), the watcher reads that pull request again from GitHub before it records
anything, so an older read never undoes a newer one, and a verdict is read again when the shared
read is at another head than the pull request. A repository's merge methods are read once an hour. A verdict GitHub reports as unknown, as it does for a while after another pull request of the
repository merges, is read again at most once a minute.

When GitHub says the GraphQL limit is spent (an HTTP 200 with `X-Ratelimit-Remaining: 0` and an
error of type `RATE_LIMIT` or `RATE_LIMITED`, or a 403 or 429 with `X-Ratelimit-Remaining: 0`),
Alondra sends no more GraphQL calls to that host until the time GitHub gives in
`X-Ratelimit-Reset`, or for a minute when it gives none. Each GitHub host keeps its own limits; a
call that names no host, such as one made inside a checkout, waits while the limit is spent on any
host. The same holds for REST's limit. The rounds that read many pull requests together (the
watcher, the details of the cards and the merge verdicts) wait for the reset. A read of one pull
request (a delivery, a merge, or the watcher reading a single one) goes through REST meanwhile,
which has no review decision and no commit of the base. A merge someone accepted goes
through REST too: `PUT /repos/{owner}/{repo}/pulls/{n}/merge` with the same merge method and the head it
was accepted at, only when REST reports the pull request open at that head and clean, even for a
merge that may pass over required checks. Otherwise it waits for the reset and tries again by
itself, without going back to its node. A delivery reads the pull requests it names through REST;
the lookup of a pull request opened on one of its worktree branches that the node never registered
waits for the reset.
If REST's limit is spent too, the delivery is refused with `github_rate_limited` and the time the
limit resets, never as GitHub being unreachable.
