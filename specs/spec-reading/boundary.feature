@spec:spec-reading.boundary
@decision:spec-engine/component-boundaries
@decision:spec-engine/every-changed-file-has-a-spec @bazel
Feature: What the service's reading of specs may reach
  The service reads a task's commits with git for the spec engine and hands
  it their files and their hashes. In a project Probata reads, it asks the spec
  commands which changed files no spec covers, so a delivery and "alondra spec
  validate" answer with the same code. Besides those two it uses only what every
  part of the service that reaches the Mac shares: the domain's model, the ports,
  the core and the foundation. The parts that read specs through it, such as the
  update of a branch, use its code, and it never uses theirs.

  @id:uses-no-code-of-the-parts-that-read-through-it
  Scenario: Reading specs uses no code of the parts that read through it
    Given the source files the component "spec-reading" owns, without their tests
    When the code of Alondra they use is listed
    Then every file of their own crate they use is owned by "spec-reading"
    And the other crates of the workspace they use are exactly "alondra-core", "alondra-domain-model", "alondra-engine-ports", "alondra-foundation" and "alondra-spec-cli"
