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
holds are not read. Three rounds keep them current: the watcher, the details of the cards and the
merge verdicts. Each asks GitHub for the open pull requests of a repository together, up to 50 in
one GraphQL query, which costs one point however many of them it holds. Each round makes its own
query and decides with what it has just read: no round is answered with a read another one made,
so when the three read at the same moment GitHub gets three queries per repository. A
repository's merge methods are read once an hour. A verdict GitHub reports as unknown, as it does
for a while after another pull request of the repository merges, is read again at most once a
minute, however often anything else changes.

When GitHub says the GraphQL limit is spent (an HTTP 200 with `X-Ratelimit-Remaining: 0` and an
error of type `RATE_LIMIT` or `RATE_LIMITED`, or a 403 or 429 with `X-Ratelimit-Remaining: 0`),
Alondra starts no more GraphQL calls to that host until the time GitHub gives in
`X-Ratelimit-Reset`, or for a minute when it gives none; `gh pr diff`, the diff a card shows, is held
the same way. Each GitHub host keeps its own limits; a call that names no host, such as the lookup
inside a checkout of the pull request of its branch, is not started while the limit is spent on
any host. The same holds for REST's limit and the calls Alondra makes with `gh api`; `gh search`, which
GitHub limits apart, is never held. What Alondra knows of the limits lives in memory: after a
restart it learns them again from GitHub's next answer. A checkout whose clone left no
`origin/HEAD` learns its default branch from the remote with `git ls-remote`, which spends nothing of
either limit.

While GraphQL's limit is spent, the rounds that read many pull requests together wait for the reset.
A read of one pull request goes through REST instead: the watcher's read of a pull request a node
was seen opening, a check of which pull request answers at an address, the read of a delivery's pull
requests, the merger's reads before and after a merge, whether a pull request is a draft, its merge
verdict, the description a card shows, and a repository's merge methods. REST has no review decision
and no commit of the base. Every other `gh pr`, `gh repo`, `gh issue` and `gh api graphql` call
waits for the reset, among them: whether a pull request is in GitHub's merge queue, its branch name,
the head a diff is read at, closing, retargeting or marking a pull request ready, the account's
permission on the repository, the repository's default branch, and finding a moved pull request by
its node id. A merge someone accepted goes through REST too: `PUT
/repos/{owner}/{repo}/pulls/{n}/merge` with the same merge method and the head it was accepted at,
only when REST reports the pull request open at that head and clean, even for a merge that may pass
over required checks. Otherwise that pull request waits for the reset and is merged then by itself,
without going back to its node; the other accepted pull requests go on meanwhile. A final delivery does not look, while GraphQL's limit is spent, for a pull
request opened on one of its worktree branches that the node never registered; the pull requests it
names are read through REST. If REST's limit is spent too, a final delivery is refused with
`github_rate_limited` and the time the limit resets, never as GitHub being unreachable.
