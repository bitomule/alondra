# Specs that do not collide

Status: approved 2026-12-08, to be built in phases. Each phase ships only when the replay of real
history below shows it removes collateral invalidations and misses none.

## The problem, measured

A validation is invalidated when the fingerprint of what it rests on changes. Today those
fingerprints are broader than what each validation is about, so unrelated work re-opens it:

- Combining two changes that were each fully validated (pull requests 922 and 923, both small
  fixes in one file) re-opened 45 validations: 2 suites, 6 judgments and 37 derived checks.
- A judged scenario with no evidence pattern rests on its whole component: any change in its
  inputs asks an agent to judge it again.
- An adequacy check rests on the whole test file of every test that declares the scenario.
- One architecture document of 8,280 lines is an input of three components: one sentence re-runs
  their suites.
- The catch-all component owns every file no other component owns (agent instructions, docs) and
  its suite runs every test: a prose edit re-runs all tests, in every open pull request that takes
  it in.
- A test inside that catch-all suite asserts that everything else is validated, so the suite must
  run last and any later record makes it stale again.

On 2026-12-08 the node sessions spent 342 turns and 57M tokens in the spec loop alone, and two
tasks ran about 300 test commands each.

## Rules

Every rule is checked by `alondra spec lint`, deterministic and offline. The engine stays generic:
it knows files, commands and text, never a build system.

1. **The scenario and the section are the units.** Every scenario and every reference section has
   a stable id and its own fingerprint over its normalized text. Editing a neighbour changes
   nothing for it.
2. **A test is fingerprinted by its own function**, the one carrying the `spec:` marker, not by its
   file.
3. **A suite rests on what its tests read.** A suite may declare an `inputs` command that prints the
   files its tests depend on, one path per line. The engine runs it and fingerprints those files.
   Each project chooses the command (a build-graph query, a coverage map, a static list). Without
   it the suite rests on its component, as today, and the lint reports it.
4. **No catch-all.** Lint refuses a suite that names no inputs command while owning more than a set
   number of files, and two components owning the same file.
5. **A judgment declares its scope**: files, line ranges or document sections. Lint refuses a judged
   scenario whose scope is a whole component. The verdict is keyed on the criterion, the scoped
   evidence, the judging instructions' version and the model.
6. **Documents are cited by section.** A reference or judgment cites a section id; its fingerprint
   is that section's text. Lint reports a cited document above a size limit with no sections.
7. **Dependencies name an interface.** `depends_on` may point at another component's declared
   interface files or scenario ids; only those enter the fingerprint.
8. **Global inputs are few and declared**: toolchain pins, lockfiles, CI configuration. They are the
   only files that may invalidate every suite.
9. **Nothing validates the validations from inside a suite.** "Everything is validated" is the CI
   step, never a test of a suite.
10. **Every invalidation says why.** `alondra spec validate --why` names, per stale validation, the
    file or section whose change made it stale, so coupling is visible.

## Proof for every phase

A rule only ships when it is proven on the Alondra repository itself, by two measurements that
the phase adds to `alondra spec`:

- **Replay** (`alondra spec replay <from>..<to>`): for each commit on the main line, and for each
  merge of two branches, count the validations it re-opens, split into *direct* (the commit changed
  what the validation is about) and *collateral* (everything else). The baseline is the last 30 days
  of main before the phase; the phase must cut collateral re-opens and keep direct ones identical.
- **No missed invalidation**: property tests that change a file, a test function, a scenario or a
  section a validation really rests on and expect it stale, and change one it does not rest on and
  expect it valid. A phase that narrows a fingerprint without this test does not ship.

Then one real task runs through Alondra on the new version, and its validation rounds, turns and
test commands are compared with the tasks of 2026-12-08.

## Phases

0. **Measure.** `alondra spec replay` and `--why`; the baseline on Alondra's history, with the 922
   and 923 merge as a recorded case.
1. **Lint.** Rules 4–9 reported on Alondra's repository, as warnings first.
2. **Narrow fingerprints.** Scenario, section and test-function units (rules 1, 2, 5, 6); the
   adequacy change is pull request 921.
3. **Suite inputs command** (rule 3), generic. The Alondra repository configures its own command
   in its specs, with its build graph; nothing in the engine or the daemon names it.
4. **Reorganize Alondra's own specs** following the lint: the catch-all suite runs only what no
   other suite covers, the state-machines document is cited by section, the "everything validated"
   test leaves the suite. Lint warnings become errors.
5. **Skills.** `spec-design` teaches the rules and the lint for any project and any stack;
   `spec-validation` scopes each judgment and reads `--why` before re-validating.
