@spec:spec-components.boundary
@decision:component-boundaries
@decision:generated-boundaries
Feature: What the component generator may reach
  The generator of the Bazel components is a tool of this repository. It reads the Bazel graph, the
  listed files and the boundaries under the specs folder, and writes generated boundaries. It uses
  no code of the spec engine or of Alondra, so the engine stays free of anything about Bazel.

  @id:uses-no-other-component @boundary:dependencies
  Scenario: The generator depends on no other component
    Given the boundary of "spec-components" and the files under "tools/specs"
    When they are read
    Then the boundary owns "tools/specs/**" and its "depends_on" list is empty
    And no file under "tools/specs" imports, loads or names a path under "crates/"
