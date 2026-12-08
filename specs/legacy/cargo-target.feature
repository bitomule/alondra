@spec:legacy.cargo-target
@decision:cargo-builds-stay-out-of-worktrees
Feature: Cargo never builds in a checkout of this repository
  This repository builds and tests only through Bazel. A cargo build writes a "target" folder of
  several gigabytes into the checkout, outside Bazel's bounded caches. The repository's own Claude
  Code settings refuse a cargo command that compiles before it runs, and remove any cargo "target"
  folder that appears in the checkout after a shell command, telling the agent what was removed,
  how much space it freed and to use Bazel.

  @id:compiling-command-refused
  Scenario Outline: A cargo command that compiles is refused before it runs
    Given an agent in a checkout of this repository
    When it runs the shell command "<command>"
    Then the command does not run
    And the agent reads that cargo does not build here and that "bazelisk build //crates/<crate>:<target>" or "bazelisk test" builds and tests it

    Examples:
      | command                                   |
      | cargo build                               |
      | cargo test -p alondra-core                |
      | cd crates/core && cargo check             |
      | cargo run --bin alondra                   |
      | cargo clippy --all-targets                |
      | cargo +nightly build                      |
      | CARGO_TARGET_DIR=/tmp/t cargo build       |

  @id:other-commands-run
  Scenario Outline: Other commands run as before
    Given an agent in a checkout of this repository
    When it runs the shell command "<command>"
    Then nothing refuses it

    Examples:
      | command                                |
      | bazelisk test //crates/core:core_test  |
      | cargo metadata --format-version 1      |
      | cargo tree -p alondra-core             |
      | grep -rn "cargo build" AGENTS.md       |

  @id:target-removed-after-command
  Scenario: A cargo target folder that appears is removed and the agent is told
    Given a checkout of this repository with no "target" folder
    And a shell command left a folder "target" of 5.3 GB beside the root "Cargo.toml"
    When that shell command ends
    Then the folder "target" does not exist
    And the agent reads that a cargo "target" folder of 5.3 GB was removed and that this repository builds only with Bazel

  @id:tracked-target-untouched
  Scenario: A folder named target that git tracks is left alone
    Given a checkout where git tracks the file "docs/target/notes.md"
    When a shell command ends
    Then "docs/target/notes.md" still exists
    And the agent is told nothing
