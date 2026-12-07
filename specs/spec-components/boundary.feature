@spec:spec-components.boundary
@decision:component-boundaries
@decision:generated-boundaries
Feature: What the component generator may reach
  The generator of the Bazel components is a tool of this repository. It reads the Bazel graph, the
  listed files and the boundaries under the specs folder, and writes generated boundaries. The
  generator itself uses no code of the spec engine or of Alondra, so the engine stays free of
  anything about Bazel. Only its tests use the spec engine library, to check that what it writes
  loads.

  @id:uses-no-other-component @boundary:dependencies
  Scenario: The generator depends only on the spec engine, and only through its tests
    Given the boundary of "spec-components", the files under "tools/specs" and the Make target "spec-components"
    When they are read
    Then the boundary owns "tools/specs/**" and its "depends_on" list is exactly "spec-engine"
    And neither "tools/specs/spec_components.py" nor the Make target "spec-components" imports, loads, runs or names a path under "crates/"
    And the only files under "tools/specs" that name a path under "crates/" are under "tools/specs/tests" and name only "crates/spec-engine"
