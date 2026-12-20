@spec:spec-cli.boundary
@decision:spec-engine/component-boundaries
@decision:legacy/ci-builds-the-spec-validator-from-the-pull-request
Feature: What the spec commands may reach
  The spec commands are a small crate that only the spec engine and published libraries feed, so a
  continuous integration run compiles them in a few minutes with Bazel, without the rest of Alondra.

  @id:depends-only-on-the-spec-engine @unit
  Scenario: The spec engine is the only crate of the workspace it uses
    Given the manifest "crates/spec-cli/Cargo.toml" and the Bazel targets of "crates/spec-cli"
    When the crates of the workspace they depend on are listed
    Then the list is exactly "alondra-spec-engine"
