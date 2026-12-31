@spec:ci.buildbuddy
@decision:ci-secrets-live-in-protected-environments @bazel
Feature: GitHub Actions reads the remote cache and reports to BuildBuddy
  Three workflows use BuildBuddy: the check of a pull request, the warming of the remote cache on
  main and the release. The check of a pull request reads the remote cache and never writes to it, so
  the spec validator and the test results main left are downloaded instead of computed again; the
  warming builds that same validator and runs the Linux tests nobody passed on the same kind of
  machine, because a cache filled on macOS holds nothing a Linux runner can use. The three
  send what they build and test to BuildBuddy, marked as CI with the commit and the repository. A
  report that cannot be sent never fails a workflow, and a check whose cache does not answer builds and
  tests without it. The key reaches Bazel through a credential helper that reads a file, so it is never one
  of Bazel's options, which Bazel prints and reports. A pull request from a fork gets no key: it runs
  the same command as a build that knows nothing of BuildBuddy.

  @id:check-with-key
  Scenario: With the key the check reads the cache and reports
    Given the file "BUILDBUDDY_API_KEY_FILE" names holds a key and "COMMIT_SHA" is "0123456789abcdef0123456789abcdef01234567"
    When the check builds "//crates/alondra:alondra-spec"
    Then it runs "bazelisk build --config=ci --config=pull-request --build_metadata=COMMIT_SHA=0123456789abcdef0123456789abcdef01234567 //crates/alondra:alondra-spec"
    And then "bazelisk shutdown", which waits for the report to be sent and whose exit code is ignored
    And the key file is gone when the job ends, whether the build or the tests passed or failed

  @id:check-without-key
  Scenario Outline: Without the key the check builds as it always did
    Given the file "BUILDBUDDY_API_KEY_FILE" names is <state>
    When the check builds "//crates/alondra:alondra-spec"
    Then the only program it runs is "bazelisk build --config=ci //crates/alondra:alondra-spec", and its exit code is the check's

    Examples:
      | state  |
      | absent |
      | empty  |

  @id:check-survives-buildbuddy
  Scenario Outline: A check that BuildBuddy fails builds without it
    Given the file "BUILDBUDDY_API_KEY_FILE" names holds a key and the first build exits <code>
    When the check builds "//crates/alondra:alondra-spec"
    Then it runs "bazelisk build --config=ci //crates/alondra:alondra-spec" once, and that exit code is the check's
    And its output says "BuildBuddy failed (exit <code>): building without it"

    Examples:
      | code |
      | 32   |
      | 34   |
      | 38   |
      | 39   |
      | 45   |

  @id:tests-survive-buildbuddy
  Scenario: Tests that BuildBuddy fails run without it
    Given the file "BUILDBUDDY_API_KEY_FILE" names holds a key and building the list of tests exits 39 with it
    When the check of the pull request runs the tests without a pass
    Then it lists and tests them again without BuildBuddy, and that exit code is the step's

  @id:check-keeps-a-real-failure
  Scenario: A build that does not compile is not tried again
    Given the file "BUILDBUDDY_API_KEY_FILE" names holds a key and the first build exits 1
    When the check builds "//crates/alondra:alondra-spec"
    Then it runs one build and exits 1

  @id:report-never-fails
  Scenario: A report that cannot be sent never fails a build
    Given the repository's ".bazelrc"
    When the configuration "report" is read
    Then it sets "--bes_backend=grpcs://remote.buildbuddy.io" with "--bes_upload_mode=fully_async" and "--bes_timeout=60s"
    And it sets "--experimental_build_event_upload_strategy=local", so no file is uploaded with the report

  Scenario: No build waits for its report to be sent
    Given the repository's ".bazelrc" and a report backend set outside the repository, as in a "~/.bazelrc"
    When the options every command takes without a configuration are read
    Then they set "--bes_upload_mode=fully_async", so Bazel ends when the build does and sends the report in the background
    And they set no "--bes_backend", so a clone sends no report of its own

  @id:report-names-the-build
  Scenario: A report says it comes from CI and from which repository
    Given the repository's ".bazelrc"
    When the configuration "report" is read
    Then its build metadata is exactly "ROLE=CI", "REPO_URL=https://github.com/bitomule/alondra" and "DISABLE_COMMIT_STATUS_REPORTING=true"
    And no configuration outside "report" sets a "--bes_backend" other than the empty one of "ci"

  @id:pull-request-never-writes
  Scenario: The configuration of a pull request cannot write to the cache
    Given the repository's ".bazelrc"
    When the configuration "pull-request" is read with every configuration it names
    Then it reads "grpcs://remote.buildbuddy.io" as its remote cache and sets "--config=report"
    And the last value of "remote_upload_local_results" is false

  @id:key-is-never-an-option
  Scenario: The key is never one of Bazel's options
    Given the workflows under ".github/workflows", the repository's ".bazelrc" and a release job with "BUILDBUDDY_API_KEY" set
    When the options and the environment each one gives Bazel are read
    Then no option is "--remote_header", "--remote_cache_header" or "--bes_header"
    And the key comes from "--credential_helper=remote.buildbuddy.io=%workspace%/tools/buildbuddy-credential-helper.sh"
    And "BUILDBUDDY_API_KEY" is not in that environment

  @id:helper-reads-the-file
  Scenario: The credential helper reads the key of a runner from its file
    Given "BUILDBUDDY_API_KEY_FILE" names a file that holds the key "AbC123xyz"
    When Bazel asks "tools/buildbuddy-credential-helper.sh" for the credentials of "https://remote.buildbuddy.io"
    Then it answers with the header "x-buildbuddy-api-key" of value "AbC123xyz" and writes nothing to stderr
    And when that file is absent or holds no key it exits 1, with a message that does not repeat what the file holds
    And without "BUILDBUDDY_API_KEY_FILE" it reads the key from the Keychain, as before

  @id:main-fills-the-linux-cache
  Scenario: Main leaves in the cache what the check of a pull request builds
    Given ".github/workflows/warm-remote-cache.yml" and ".github/workflows/ci.yml"
    When their jobs are read
    Then a job "linux" of the first runs on the machine of the job "CI", in the environment "cache-warm"
    And it runs "bazelisk build --config=ci --config=warming --config=report" on the target the check builds, with the commit as "COMMIT_SHA"

  @id:main-reports
  Scenario: Main reports what it builds and tests
    Given ".github/workflows/warm-remote-cache.yml"
    When the Bazel commands of its jobs are read
    Then each "build" and each "test" passes "--config=report" and "--build_metadata=COMMIT_SHA=$GITHUB_SHA"

  @id:release-reports
  Scenario Outline: A release reports what it builds and tests when it has the key
    Given "GITHUB_ACTIONS" is "true", "GITHUB_SHA" is the release commit and "BUILDBUDDY_API_KEY" is <key>
    When the release job calls Bazel
    Then <report>

    Examples:
      | key     | report |
      | set     | each "build" and each "test" passes "--config=report" and that commit as "COMMIT_SHA", and no other command does |
      | not set | no call passes "--config=report" |
