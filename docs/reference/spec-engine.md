# The spec engine

What the spec engine is for and how its pieces fit, in plain words. The specs under
`specs/spec-engine/` are the source of truth; where this page disagrees with one, the spec wins.

## Specs, and the tests that say which scenario they verify
<!-- section: spec-engine.specs-and-tests explains: spec-engine.feature-format, spec-engine.parts, spec-engine.scenario-ids, spec-engine.markers, decision:gherkin-syntax-without-a-runner, decision:own-gherkin-reader -->

A spec is one `.feature` file that describes one behaviour as a list of scenarios. Each scenario
has an identifier of its own, so you can reword its title as often as you like and nothing that
points at it breaks. The file uses the Given/When/Then syntax only as a way of writing: nothing
runs the steps.

A spec may keep diagrams and mockups next to its file, cited with a tag by the spec or by one
scenario. They illustrate the rules, and changing one asks for the validations of what it
illustrates again.

Tests stay where they are, in the framework each project already uses. A test says which scenario
it verifies with a comment above it. The spec never lists its tests, so the link is written once,
next to the code that would break it.

## Where a scenario can be seen
<!-- section: spec-engine.seen-in-overview explains: spec-engine.seen-in, decision:a-scenario-names-where-it-is-seen -->

A passing test proves only what the test can see. A unit test of the code behind a screen passes
while the screen still shows the wrong thing, so it cannot prove a scenario about the screen.

Each scenario names the lowest place that shows it: `test` (a test of the code), `snapshot` (the
screen drawn inside a test, as an image or as text) or `app` (the running app). Each suite names
where its tests look. A proof counts at its own place and below: a snapshot suite proves a
`snapshot` or a `test` scenario, never an `app` one. A judgment of a capture or a video counts at
any place, because whoever judges it checks that the capture comes from where the scenario says.
A scenario proved only lower than its place is reported as seen below its place, with the place it
needs and the places its suites look at, and it is not validated until a test or a capture from
the right place proves it.

A component that declares screens in its boundary must name the place of every scenario, usually
once for the whole spec. Naming or changing a place re-opens no validation: the place enters no
fingerprint, and the check is made again every time the specs are read.

## Components and what they promise
<!-- section: spec-engine.components explains: spec-engine.boundary, spec-engine.contract, spec-engine.patterns, boundary:spec-engine, decision:component-boundaries -->

A component is a part of the project that can be deleted and written again. Its boundary file
says which files it owns, which of them may be regenerated, what else its result depends on and
how its tests run. The boundary only draws the line. Everything a new implementation must keep
(the public surface, what it may depend on, the stored data it must still read) is written as a
scenario with a test, like any other behaviour.

## Knowing what is validated
<!-- section: spec-engine.validation explains: spec-engine.fingerprints, spec-engine.ledger, spec-engine.validation, spec-engine.run-plan, decision:engine-reads-through-its-caller, decision:ledger-holds-fingerprints-only, decision:engine-never-runs-anything, decision:suite-level-pass -->

Every validation is stored with a fingerprint of what it looked at. When any of that changes, the
validation is stale and has to be done again; when nothing it looked at changes, it stays valid.
That is how a project keeps its specs alive without validating everything on every change.
Deciding that a test checks its scenario looks at that test alone when the engine can name the
test under its marker: its own lines, not the rest of the file it sits in, so editing one test asks
again only about the scenarios it declares. Under a marker where it names no test, it looks at the
whole file. A judgment recorded when every test was looked at as its whole file still counts until
one of those files changes.

There are two kinds of validation. Running a suite of tests is deterministic: it passed or it did
not. Deciding that a test really checks its scenario, or that a capture or a video shows what the
scenario says, is a judgment, and it is always labelled as one.

Validating only compares and reports. It never runs a command and never starts an agent: it says
what is missing, and whoever is in charge runs it and records the result.

Most files a fingerprint covers are only hashed, never parsed: the sources a component owns and
the captures a judged scenario points at. For those the engine asks its caller for the file's
SHA-256 instead of its bytes, so a caller that already knows it (the service keeps it by git
object) hands it over without reading the file again, and the fingerprint is the same either way.
A pattern or a segment with no star is compared as a whole, not letter by letter, because a
repository of thousands of files is matched against every pattern of every component.

## Entries that remember, and branches that join
<!-- section: spec-engine.ledger-merge-overview explains: spec-engine.ledger, spec-engine.ledger-merge, spec-cli.merge-driver, decision:ledger-entries-keep-recent-fingerprints -->

How much an entry remembers depends on the ledger format the project declares in
`alondra.toml`. With format 2, a ledger entry remembers the last 8 states it was validated at,
newest first. Validating again at a new state puts it in front; a ninth pushes out the oldest.
With format 1, an entry remembers only the last state, and validating again replaces it. An entry
counts as valid when one of the states it remembers is the current one, and for a judgment, the
verdict given at that state is the one that counts.

With format 2, because an entry remembers several states, two branches that validated the same
suite no longer fight over one line. Their two versions join: the newest state of each branch in
turn, never the same one twice, up to 8. With format 1 the join keeps the version of the branch
being merged into (ours).
In both formats, if both judged the very same state and disagree, the objection wins.
`alondra spec merge-ledger` does that join as a git merge driver, so a merge on your machine never
stops on the ledger. A merge done on the code host does not run it: the tool that brings a pull
request's branch up to date there does the same join for each conflicting ledger entry with
format 2, and takes main's version of it with format 1. The branch's own suites are run again
where an entry no longer matches.

Joining keeps what each branch proved, but proves nothing about the merged result. When both
branches changed what a suite covers, the merged state is one neither validated, and the suite is
stale until someone runs it again.

Entries written in either format always read. The next validation writes them in the format the
project declares: a project on format 1 keeps single-state entries until it moves to format 2.

## Settings, decisions and this reference
<!-- section: spec-engine.documents explains: spec-engine.settings, spec-engine.decisions, spec-engine.reference, spec-engine.packet, decision:settings-in-one-committed-file, decision:three-levels-only-specs-rule -->

A project turns all of this on in `alondra.toml`. Without that file nothing changes.

Lasting decisions are short records with a status. A spec can cite the decisions it rests on, and
only accepted ones. Pages like this one explain the product in plain language: each section says
which specs it explains, and it is flagged for review when they change. An agent that starts work
on a component receives a packet with its specs, its boundary and the decisions behind them, and
the packet always says that specs win over any other text.
