# Tests left out of the whole run

Every Bazel test target runs and is recorded on its own; a test that must not run carries the tag
`manual` and is listed. The specs under `specs/manual-tests/` are the source of truth; where this page
disagrees with one, the spec wins.

## A test left out is a listed one
<!-- section: manual-tests.manual-tests-overview explains: manual-tests.manual-tests, decision:every-test-runs-by-bazel-target -->

Every Bazel test target belongs to the whole run of the repository, which records one result per
target. A test that must not run there, because it needs a real machine, an account or a release,
carries the tag `manual` in its BUILD file. The tests tagged `manual` are kept in a list beside the
test that checks it, so a new one shows up in the pull request that tags it.


