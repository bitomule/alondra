@spec:legacy.pinned-tools
@decision:pinned-tools-live-in-one-mac-cache
Feature: A pinned tool starts without Bazel
  The developer tools this repository pins (today "simpool") are prepared once per pinned version
  for the whole Mac, in "~/Library/Caches/alondra/tools/<tool>/<sha256>/<tool>", keyed by the
  SHA-256 the repository pins, and never inside a checkout. The launcher Bazel installs into
  "~/.local/bin" runs that prepared copy at once, from any checkout or worktree that pins the same
  version, without running Bazel or waiting in the build queue. Only the explicit preparation,
  "make tools" (bazel/env/ensure.sh), which the repository's Bazel wrapper also runs before each
  Bazel command, builds a version the cache does not hold. Inside a repository that pins the tool
  the launcher never runs a copy found on PATH; outside one it runs the next copy on PATH, as before.

  @id:prepared-version-starts-without-bazel @all-tests
  Scenario: Two checkouts with a prepared version start the tool without Bazel
    Given two checkouts that both pin "simpool" at the same SHA-256, and that version prepared in the Mac's tool cache
    When "simpool status" runs in each checkout
    Then each runs "<cache>/simpool/<sha256>/simpool" with the argument "status"
    And no Bazel command runs

  @id:new-version-prepared-once @all-tests
  Scenario: A new pinned version is prepared once for the whole Mac
    Given two checkouts that pin "simpool" at a SHA-256 the Mac's tool cache does not hold
    When "make tools" runs in the first checkout and then in the second
    Then Bazel runs once, in the first checkout
    And the cache holds "<cache>/simpool/<sha256>/simpool", executable, whose SHA-256 is the pinned one

  @id:prepared-copy-matches-the-pin @all-tests
  Scenario: A built file that does not match the pin is not kept
    Given a checkout that pins "simpool" at a SHA-256 the cache does not hold
    When the preparation receives a built "simpool" whose SHA-256 is another
    Then it ends with 1, printing the pinned and the received SHA-256
    And the cache holds nothing for that version

  @id:unprepared-version-fails-fast @all-tests
  Scenario: A version that is not prepared fails at once and says how to prepare it
    Given a checkout that pins "simpool" at a SHA-256 the cache does not hold, and another "simpool" on PATH
    When "simpool status" runs in that checkout
    Then it ends with 1 without running Bazel or the "simpool" on PATH
    And it prints one line: 'simpool: the pinned simpool (sha256 <first 12 digits>) is not prepared on this Mac; run "make tools" in <checkout>'

  @id:outside-a-pinning-repo-uses-path @all-tests
  Scenario: Outside a repository that pins it the launcher runs the next copy on PATH
    Given a folder outside any repository that pins "simpool", and a "simpool" on PATH after the launcher
    When "simpool status" runs there
    Then that "simpool" runs with the argument "status", never another copy of the launcher

  @id:bazel-commands-prepare-first @all-tests
  Scenario: A Bazel command of the checkout prepares the pinned tools before it runs
    Given the repository's Bazel wrapper "tools/bazel"
    When it runs a Bazel command other than clean, shutdown, version or help, outside CI
    Then it runs the preparation "bazel/env/ensure.sh" before running Bazel
