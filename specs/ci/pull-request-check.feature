@spec:ci.pull-request-check
@decision:ci-builds-the-spec-validator-from-the-pull-request
Feature: A pull request is checked against its specs
  The check GitHub requires before a pull request merges into main is one job named "CI". It
  compiles the spec validator "alondra-spec" with Bazel, through bazelisk and the "ci" configuration
  that uses no remote cache, from the tree of the pull request itself, and runs "alondra-spec
  validate", which runs no test and writes nothing: it ends with 0 only when every suite and
  judgment the specs list is recorded as valid for that tree. Nothing of musts is downloaded or run.
  The job holds no secret and can publish nothing. That build, and a release's, refuses a dependency
  change that left "MODULE.bazel.lock" behind.

  @id:one-job-named-ci @unit
  Scenario: One job named CI
    Given the workflow ".github/workflows/ci.yml"
    When it is read
    Then it has exactly one job, whose id and name are both "CI"
    And it runs for pull requests into "main" and for manual runs, and for nothing else

  @id:builds-the-validator-from-the-pull-request @unit
  Scenario: The validator comes from the tree it checks
    Given the steps of the job "CI"
    When they are read in order
    Then the first checks out the pull request with "actions/checkout"
    And a later step runs "bazelisk build --config=ci //crates/alondra:alondra-spec" in that checkout
    And the last step runs, in that checkout, the "alondra-spec" that build produced with the single argument "validate", so its exit code is the job's

  @id:pinned-rust @unit
  Scenario: The Rust toolchain is pinned by the repository's Bazel configuration
    Given the workflow ".github/workflows/ci.yml"
    When it is read
    Then it contains neither "rustup" nor "cargo"
    And the Rust version the build uses is the one the repository's Bazel configuration fixes

  @id:no-musts @unit
  Scenario: Nothing of musts is left in the check
    Given the workflow ".github/workflows/ci.yml"
    When it is read
    Then it contains neither "musts" nor "MUSTS"

  @id:holds-no-privilege @unit
  Scenario: The job holds no secret and publishes nothing
    Given the workflow ".github/workflows/ci.yml"
    When it is read
    Then its permissions are exactly "contents: read" and no job widens them
    And it names no secret and is not started by "pull_request_target"
    And its only action is "actions/checkout" pinned to a 40-character commit, with "persist-credentials" false
    And the job has a "timeout-minutes"

  @id:stale-module-lock-refused @unit
  Scenario: A dependency change without its lock is refused
    Given the repository's ".bazelrc"
    When the lock mode of each configuration is read
    Then "ci" and "release" set "--lockfile_mode=error", so Bazel ends with an error when "MODULE.bazel.lock" does not match "MODULE.bazel"
    And no "--lockfile_mode" is set outside a configuration, so a local build updates the lock
