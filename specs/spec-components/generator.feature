@spec:spec-components.generator
@decision:each-bazel-package-is-a-component
@decision:generated-boundaries
Feature: One generated component per Bazel package
  "make spec-components" writes one boundary per Bazel package from the graph Bazel reports. Every
  package except the root that has at least one file in the rest (owned by no component written by
  hand) gets "specs/pkg-<package path>/boundary.toml", where the path's "/" become "-" and leading
  dots are dropped. The component owns every file of its package, those a hand-written component
  also owns included, and none of a subpackage. It depends on the components that own what its
  tests read. Its one suite, "tests", runs the tests of its package alone. The tests that read
  the whole repository go into a component of their own. The output depends only on the graph, the
  listed files and the boundaries written by hand, so running it again changes nothing. The tests
  of the generator read example graphs, never Bazel itself.

  @id:one-component-per-package
  Scenario: A package with files in the rest
    Given a build graph where the package "crates/billing" has the test "//crates/billing:billing_test" and no file of it is owned by a component written by hand
    When the generator runs
    Then it writes "specs/pkg-crates-billing/boundary.toml" with id "pkg-crates-billing" and generated "make spec-components"
    And its only suite is "tests", whose command is exactly "bazelisk", "test", "//crates/billing:all", with timeout_minutes 60

  @id:owns-its-package-not-its-subpackages
  Scenario: A package with a subpackage
    Given a build graph with the package "tools", holding "tools/report.py" and "tools/testdata/a.json", and the package "tools/layers", holding "tools/layers/BUILD.bazel"
    When the generator runs
    Then the "owns" patterns of "pkg-tools" match "tools/report.py" and "tools/testdata/a.json" and do not match "tools/layers/BUILD.bazel"
    And the "owns" patterns of "pkg-tools-layers" match "tools/layers/BUILD.bazel"

  @id:owns-files-a-hand-component-owns
  Scenario: A package partly owned by a component written by hand
    Given a build graph with the package "crates/views", holding "crates/views/src/card.rs" and "crates/views/src/lib.rs", and a hand-written component "delivery-card" that owns "crates/views/src/card.rs"
    When the generator runs
    Then the "owns" patterns of "pkg-crates-views" match both "crates/views/src/card.rs" and "crates/views/src/lib.rs"
    And the boundary of "delivery-card" keeps its bytes

  @id:package-owned-by-hand-is-not-generated
  Scenario: A package whose every file a hand-written component owns
    Given a build graph with the package "crates/ledger" and a hand-written component "ledger" that owns "crates/ledger/**"
    When the generator runs
    Then no folder "specs/pkg-crates-ledger" exists

  @id:root-package-stays-in-the-rest
  Scenario: The root package
    Given a build graph whose root package holds "Makefile" and "docs/guide.md", and a hand-written component "legacy" that sets owns_rest = true
    When the generator runs
    Then no boundary is written for the root package
    And "Makefile" and "docs/guide.md" are "covered" by "legacy"

  @id:depends-on-what-its-tests-read
  Scenario: Dependencies come from what the tests read
    Given a build graph where the tests of "crates/billing" depend on targets of "crates/core", of "crates/ledger" (owned whole by the hand-written component "ledger"), of the root package, and of the external repository "@crates"
    When the generator runs
    Then "depends_on" of "pkg-crates-billing" is exactly "legacy", "ledger", "pkg-crates-core", in that order

  @id:package-without-tests-has-no-suite
  Scenario: A package without tests
    Given a build graph where the package "fixtures/views" has no test target and its files are in the rest
    When the generator runs
    Then "specs/pkg-fixtures-views/boundary.toml" is written with no suite

  @id:whole-repo-tests-apart
  Scenario: Tests that read the whole repository
    Given a build graph where the package "tools" has the tests "//tools:unit_test" and "//tools:layers_test", and only "//tools:layers_test" depends on "//:tree"
    When the generator runs
    Then the suite "tests" of "pkg-tools" runs exactly "bazelisk", "test", "--", "//tools:all", "-//tools:layers_test", and its "depends_on" comes only from "//tools:unit_test"
    And "pkg-tools-whole-repo" has the same "owns" patterns as "pkg-tools", a suite "tests" that runs exactly "bazelisk", "test", "//tools:layers_test", and depends on every other component of the project whose id does not end in "-whole-repo", "legacy" included

  @id:packages-in-a-cycle-are-one-component
  Scenario: Packages whose tests read each other
    Given a build graph where the tests of "crates/a" read "crates/b" and the tests of "crates/b" read "crates/a"
    When the generator runs
    Then it writes one component "pkg-crates-a" whose "owns" patterns match the files of both packages and whose suite runs exactly "bazelisk", "test", "//crates/a:all", "//crates/b:all"
    And no folder "specs/pkg-crates-b" exists

  @id:the-result-loads
  Scenario: The written components load in the spec engine
    Given the example build graph of the generator's tests and its hand-written components
    When the generator runs and the project is loaded
    Then it loads with no problem and no "dependency_cycle"

  @id:gone-packages-are-removed
  Scenario: A package that no longer exists
    Given "specs/pkg-crates-old/boundary.toml" with generated = "make spec-components", a hand-written "specs/billing/boundary.toml", and a build graph without the package "crates/old"
    When the generator runs
    Then "specs/pkg-crates-old" no longer exists and "specs/billing/boundary.toml" keeps its bytes

  @id:same-graph-same-bytes
  Scenario: Running twice
    Given a build graph and the boundaries the generator wrote from it
    When the generator runs again on the same graph
    Then every file under "specs" keeps its bytes

  @id:failed-query-writes-nothing
  Scenario: Bazel cannot report the graph
    Given a query of the build graph that ends with a code other than 0
    When the generator runs
    Then it ends with a code other than 0, prints the query's error, and no file under "specs" changes
