@spec:ci.pull-request-check
@decision:ci-builds-the-spec-validator-from-the-pull-request @bazel
Feature: A pull request is checked against its specs
  The check GitHub requires before a pull request merges into main is one job named "CI". It
  compiles the spec validator "alondra-spec" with Bazel, through bazelisk and the "ci" configuration,
  from the tree of the pull request itself. It then runs every test Linux can run with
  "bazelisk test --config=ci --build_tests_only //...": a pattern, so Bazel skips each target whose
  BUILD file declares with "target_compatible_with" that it needs macOS or another Apple platform,
  and every test that depends on one, and names those tests as skipped. Last it runs "alondra-spec validate",
  which runs no test and writes nothing: it ends with 0 only when every run and judgment the specs
  list is valid for that tree and every file the pull request changes is covered by a spec. With
  Probata 0.14 that includes a green run of every test at the content of the tree, Apple tests
  included, which a Mac records in "refs/probata/ledger" with "alondra-spec run": the check never
  stands for the tests Linux skipped. Nothing of musts is downloaded or run.
  A pull request whose branch lives in this repository, and a manual run, hold one secret: a key that
  reads the remote cache and cannot write to it. A pull request from a fork holds none and uses no
  remote cache. The job can publish nothing. That build, and a release's, refuses a dependency change
  that left "MODULE.bazel.lock" behind.

  @id:one-job-named-ci
  Scenario: One job named CI
    Given the workflow ".github/workflows/ci.yml"
    When it is read
    Then it has exactly one job, whose id and name are both "CI"
    And it runs for pull requests into "main" and for manual runs, and for nothing else

  @id:builds-the-validator-from-the-pull-request
  Scenario: The validator comes from the tree it checks
    Given the steps of the job "CI"
    When they are read in order
    Then the first checks out the pull request with "actions/checkout"
    And a later step runs "python3 tools/ci/check_build.py //crates/alondra:alondra-spec" in that checkout, which builds that target with bazelisk and the "ci" configuration
    And the step before the last runs "bazelisk test --config=ci --build_tests_only //..."
    And the last step runs, in that checkout, the "alondra-spec" that build produced with the arguments "validate --base HEAD^1", so its exit code is the job's

  @id:pinned-rust
  Scenario: The Rust toolchain is pinned by the repository's Bazel configuration
    Given the workflow ".github/workflows/ci.yml"
    When it is read
    Then it contains neither "rustup" nor "cargo"
    And the Rust version the build uses is the one the repository's Bazel configuration fixes

  @id:no-musts
  Scenario: Nothing of musts is left in the check
    Given the workflow ".github/workflows/ci.yml"
    When it is read
    Then it contains neither "musts" nor "MUSTS"

  @id:holds-no-privilege
  Scenario: The job can publish nothing
    Given the workflow ".github/workflows/ci.yml"
    When it is read
    Then its permissions are exactly "contents: read" and no job widens them
    And it is not started by "pull_request_target"
    And its only action is "actions/checkout" pinned to a 40-character commit, with "persist-credentials" false
    And the job has a "timeout-minutes"

  @id:key-only-for-own-branches
  Scenario: Only a branch of this repository or a manual run gets the cache key
    Given the workflow ".github/workflows/ci.yml"
    When it is read
    Then the only secret it names is "BUILDBUDDY_API_KEY", in one step
    And that step gets it only when the event is "workflow_dispatch" or the pull request's head repository is this repository, and an empty text otherwise
    And that step writes it to a file under "RUNNER_TEMP" that only the runner's user can read, and writes no file when it is empty
    And the job names the environment "pull-request" with "deployment" false

  @id:stale-module-lock-refused
  Scenario: A dependency change without its lock is refused
    Given the repository's ".bazelrc"
    When the lock mode of each configuration is read
    Then "ci" and "release" set "--lockfile_mode=error", so Bazel ends with an error when "MODULE.bazel.lock" does not match "MODULE.bazel"
    And no "--lockfile_mode" is set outside a configuration, so a local build updates the lock

  @id:version-bump-reopens-nothing
  Scenario: Raising the version leaves every recorded result valid
    Given the files a version bump writes by hand, "Cargo.toml" and "version.bzl", and the ones it regenerates, "Cargo.lock" and "MODULE.bazel.lock"
    When what the specs say of each is read
    Then "Cargo.toml" and "version.bzl" are in the "exempt" list of "specs/ci/pull-request-check.toml" and carry no "implements:" or "spec:" comment
    And "Cargo.lock" and "MODULE.bazel.lock" are in the "ignore" list of "alondra.toml"

  @id:probata-pin-reopens-what-uses-it
  Scenario: Changing the pinned Probata reopens the specs whose code uses it
    Given the manifests of the workspace that depend on "probata"
    When their dependency on it is read
    Then each manifest names the repository and the commit itself, all of them the same
    And each carries an "implements:" comment, so its component is validated again when the pin changes
    And the root "Cargo.toml" does not name "probata"
