@spec:legacy.boundary
@decision:component-boundaries
@decision:one-component-owns-the-rest
Feature: What the rest of the repository may reach
  "legacy" owns every file of the repository that no other component owns. It is where the code
  lives until a real component is carved out of it, so it names no dependency: as the owner of
  the rest it already depends on every other component.

  @id:names-no-dependency @boundary:dependencies
  Scenario: The rest owner names no dependency
    Given the boundary of "legacy"
    When it is read
    Then it sets owns_rest = true, has no "owns" key and its "depends_on" list is empty

  @id:version-files-are-part-of-the-rest
  Scenario: Only generated files are ignored
    Given "alondra.toml"
    When its "[specs] ignore" list is read
    Then it is exactly ".musts/**", "Cargo.lock", "MODULE.bazel.lock", "Package.resolved", "agent-host/pnpm-lock.yaml" and "web/package-lock.json"
    And neither "Cargo.toml" nor "version.bzl" is in it, so both belong to "legacy"
