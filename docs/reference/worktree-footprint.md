# Disk footprint of checkouts

What keeps a checkout of this repository, and the worktree of a task, small on disk. The specs
under `specs/` are the source of truth; where this page disagrees with one, the spec wins.

## Apple test snapshots keep one variant
<!-- section: legacy.apple-test-snapshots-overview explains: legacy.apple-test-snapshots, decision:apple-test-snapshots-have-one-variant -->

The Apple snapshot tests record one reference image per component and one per full view, in
English, light appearance and default text size, named `<test>.light.png`. A check over the
tracked images under the iPhone, Mac and Mermaid snapshot folders fails on any other name and says
why. Dark mode, Spanish and larger text are covered by the localization and accessibility tests
and by the captures a pull request shows: those stay light and dark in every changed language, are
made for the pull request description and are never committed as test references.

## Cargo stays out of the checkout
<!-- section: legacy.cargo-target-overview explains: legacy.cargo-target, decision:cargo-builds-stay-out-of-worktrees -->

The repository's committed Claude Code settings refuse, before it runs, any cargo command that
compiles, and point to the Bazel target instead. After every shell command they remove a cargo
`target` folder that git does not track beside a tracked `Cargo.toml`, and tell the agent how much
space was freed. Cargo commands that only read the workspace still run.
