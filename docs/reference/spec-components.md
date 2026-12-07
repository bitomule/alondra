# Components generated from Bazel

How the packages of this repository become components of the specs. The specs under
`specs/spec-components/` are the source of truth; where this page disagrees with one, the spec wins.

## One component per package
<!-- section: spec-components.generator-overview explains: spec-components.generator, spec-components.boundary, boundary:spec-components, decision:each-bazel-package-is-a-component -->

`make spec-components` runs the generator in `tools/specs/`. It asks Bazel for its packages and for
what the tests of each one read, and writes `specs/pkg-<package path>/boundary.toml` for every
package except the root that has a file no hand-written component owns. Each of those boundaries sets
`generated = "make spec-components"`, so the spec engine asks it for no scenarios of its own.

A generated component owns every file of its package, the files a hand-written component also owns
included, and nothing of a subpackage. The files of the other generated packages its tests read,
directly or through other targets, are its `inputs`. Its `depends_on` names only a hand-written
component that owns a whole package its tests read, and `legacy` for the root package. Generated
components never depend on each other, so packages whose tests read each other stay separate
components with no cycle, and a change to one package makes stale only the suites of the packages
whose tests read it. Its suite `tests` runs `bazelisk test //<package>:all`, the tests of that
package and no other; a package without tests has no suite. The tests that read the whole
repository (those that depend on `//:tree`) go into `pkg-<package path>-whole-repo`, which depends
on every component except the other whole-repository ones, so only those tests run again on every
change.

The boundaries are committed. Run `make spec-components` after adding a package or changing what a
package's tests depend on: until then, a new package's files belong to `legacy`. Running it twice
changes nothing, and a package that no longer exists loses its folder. The generator itself uses no
code of the spec engine or of Alondra, and its tests read example graphs instead of Bazel; only a
test under `tools/specs/tests` loads, with the spec engine library, the boundaries it writes for the
example graph, kept as a fixture the other tests compare byte for byte.
