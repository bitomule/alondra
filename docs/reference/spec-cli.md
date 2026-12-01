# The spec commands

The `alondra spec` commands and `alondra-spec`, the same commands alone. The specs under
`specs/spec-cli/` are the source of truth.

## One crate for both commands
<!-- section: spec-cli.same-commands-overview explains: spec-cli.same-commands, spec-cli.boundary, decision:ci-builds-the-spec-validator-from-the-pull-request -->

The spec commands live in a crate of their own that uses no crate of the workspace other than the
spec engine. `alondra spec` and the binary `alondra-spec` both run it, so for the same repository
they print the same report and end with the same exit code: 0 when everything is valid, 1 when
something is left to validate, 2 when the specs cannot be read. A continuous integration run builds
`alondra-spec` with cargo in a few minutes, without the rest of Alondra.
