# Specs

How a project keeps its specs, what the spec engine checks and what it can and cannot guarantee.
The behaviour is specified in `specs/`; this page is the map. Where it disagrees with a spec, the
spec wins. To turn specs on in a project of your own, follow [the guide](../enable-specs.md).

## Two engines

`[specs] engine` in `alondra.toml` says who reads the specs of a project:

- **`probata`** (this repository): [Probata](https://github.com/bitomule/probata), at the release
  `Cargo.lock` pins. It owns the format, the checks, the fingerprints and the ledger; its
  reference is the source of truth for them.
- **`alondra`**, the default: Alondra's own engine, until every project that uses it has
  migrated. Its formats, ledger, states and commands are what this page describes from
  [Three levels](#three-levels) up to [Specs in a task](#specs-in-a-task).

The agents learn how to write and check the specs of either engine from the `spec-design` and
`spec-validation` skills (`plugin/skills/`), which are complete on their own.

### What a Probata project keeps

```
alondra.toml                          settings, with engine = 'probata'
specs/probata.toml                    the settings of what runs the tests and who judges
specs/<component>/<name>.feature      rules
specs/<component>/<name>.toml         state machines, dependencies, terms, boundaries
specs/<component>/adr/<id>.md         decisions
refs/probata/ledger                   what was validated, outside every branch
```

- A `Scenario` is a rule and a `Rule` the parent of its scenarios; a rule's id is its title as a
  slug, after its parents'. The installed extension runs its tests; with several, a tag
  names the one (`@bazel`).
- A state machine is a `[machine.<Name>]` table with its states and transitions. Each
  event is one check, `billing/Order/pay [bazel]`, always proven by tests: what a refused event does
  is a rule of its own.
- A test declares what it proves with a `spec:` comment and code with an `implements:` comment.
- A rule can also ask for a judgment with a tag that needs no declaration: `@agent`, `@capture`,
  `@video` or `@person`.

## What is guaranteed
<!-- implements: spec-engine -->

The guarantee reaches as far as a scenario with a test reaches, whatever the test measures:
behaviour, a performance budget, a concurrency rule.

- Every scenario is declared by at least one test or is marked as a judgment.
- A scenario passes when every suite that holds one of its tests ran well on the current
  fingerprint of its component.
- A judgment (that a test really checks its scenario, that a capture or a video shows what the
  scenario says, that a reference section is still true) is a verdict someone recorded for the
  current fingerprint. It is evidence of a judgment, never of a fact.
- Nothing is guaranteed about what no test looks at. Code written again from the specs is equal to
  the old code only as far as the scenarios and their tests can tell.
- A ledger file can be written by hand. The engine does not know who recorded a verdict: its
  caller decides who may, and a continuous integration run executes the suites again.

## Three levels

| Level | What | Rules? |
|---|---|---|
| Visual explanation | Diagrams made when they help | No. Never stored as truth |
| Reference prose | `docs/reference/*.md`, each section anchored to what it explains | No. A spec wins over it |
| Specs | Feature files, boundaries, decisions | Yes. The only input of a regeneration |

## Files

```
alondra.toml                       settings
specs/<component>/boundary.toml    the boundary of a component
specs/<component>/*.feature        its specs
specs/<component>/**               the diagrams and mockups its specs cite
specs/ledger/...                   what was validated
docs/decisions/<id>.md             lasting decisions
docs/reference/*.md                reference prose
```

### `alondra.toml`

```toml
format = 1

[specs]
enabled = true      # default false
committed = true    # default true
dir = "specs"       # default "specs"
ignore = ["Cargo.lock"]                       # generated files no component owns

[decisions]
enabled = true      # default false
dir = "docs/decisions"

[reference]
enabled = true      # default false
dir = "docs/reference"
```

No other key is accepted. Folders are relative paths inside the repository. With specs disabled
nothing is read. With `committed = false` the specs live outside the repository and a marker with
no spec is not a problem.

### Limits and unreadable files

Every file the engine parses has a size limit; a larger one is refused with `too_large` naming the
file, before it is parsed.

| File | Limit in bytes |
|---|---|
| `alondra.toml`, `boundary.toml`, a ledger file | 65536 |
| A feature file, a decision, a reference document | 262144 |
| A diagram | 65536 |
| A mockup | 2097152 |
| JUnit results handed to `read_results` | 16777216 |

A listed file the engine needs (the settings, a boundary, a feature file, a decision, a reference
document, a ledger file, a test file of a suite or a cited diagram or mockup) that the caller cannot read is refused with
`unreadable_file` naming it. An owned file, an input or a piece of evidence that cannot be read
counts as absent in its fingerprint.

### Feature files

One spec per file. Tags are words that start with `@`, on the lines above `Feature:` or above a
scenario, one or several per line.

| Where | Tag | Meaning |
|---|---|---|
| Feature | `@spec:<id>` | The identifier of the spec. Exactly one |
| Feature | `@decision:<id>` | A decision the spec rests on |
| Feature or scenario | `@diagram:<file>` | A diagram that illustrates it |
| Feature or scenario | `@mockup:<file>` | A mockup that illustrates it |
| Scenario | `@id:<id>` | The identifier of the scenario. Exactly one |
| Scenario | `@judged`, `@judged:capture`, `@judged:video` | A judgment, and the evidence it needs |
| Scenario | `@evidence:<pattern>` | Committed captures the judgment looks at. Only with `@judged:capture` |
| Scenario | `@boundary:surface`, `@boundary:data`, `@boundary:dependencies` | The scenario states a promise of the boundary |
| Scenario | `@reserved` | Kept out of the packet handed to an implementer |

Identifiers use lowercase letters, digits, dots and hyphens and start with a letter or a digit.
A scenario is named `<spec>/<scenario>`.

Lines: `Feature: <title>`, free description lines, `Background:`, `Scenario: <title>` or
`Scenario Outline: <title>`, steps that start with `Given`, `When`, `Then`, `And` or `But`,
table rows between `|`, doc strings between two lines of `"""`, `Examples:` followed by a table,
comments that start with `#`, and blank lines. Anything else is a problem. The Gherkin keywords
`Rule:`, `Example:`, `Scenarios:` and `Scenario` followed by any words other than `Outline` (such
as `Scenario Template:`) are refused wherever they appear; any other line of the description, such
as `Note: refunds are rare`, is prose. A file is at most 262144 bytes and 200 scenarios; a
`Scenario:` line inside a doc string is text and does not count.

Escapes, so that every spec is written and read back unchanged:

- Table cells: a backslash is written `\\` and a pipe `\|`. Reading a row takes `\|` as a pipe,
  `\\` as a backslash, any other backslash as itself and every other pipe as the end of a cell.
- Doc strings: a line whose text, without its indentation, is made only of backslashes and quotes
  and turns into `"""` when the escape is undone zero or more times is written escaped once more:
  each backslash as `\\` and each quote as `\"`. So `"""` is written `\"\"\"`, and `\"\"\"` is
  written `\\\"\\\"\\\"`. Undoing the escape reads `\\` as `\` and `\"` as `"`, and applies only
  to a line in which every character is part of such a pair. Reading undoes it exactly once on
  such a line and keeps every other line as written.

Canonical form: feature tags one per line, `Feature:` at column 0, description indented 2, a blank
line between blocks, feature tags in the order spec, decision, diagram, mockup, scenario tags on
one line indented 2 in the order id, judged, evidence, boundary, reserved, diagram, mockup; steps indented 4; tables and doc strings indented 6 with cells padded to the
width of their column; `Examples:` indented 4 after a blank line, its table indented 6.

### Diagrams and mockups

A spec may keep pictures next to its feature file:

```gherkin
@spec:billing.partial
@diagram:refund-flow.mmd
Feature: Partial refunds

  @id:refund-sheet @mockup:refund-sheet.png
  Scenario: The refund sheet shows what is left
```

`<file>` is a path from the folder of the feature file, with `/` between segments. It may name a
subfolder; an absolute path, a backslash, or an empty, `.` or `..` segment is
`part_outside_component`. A tag has no spaces, so neither has a file name.

| Part | Extensions | What the file holds | Limit in bytes |
|---|---|---|---|
| Diagram | `.mmd` | UTF-8 Mermaid text. Its first word, after blank lines and lines that start with `%%`, is `flowchart`, `graph`, `sequenceDiagram`, `stateDiagram`, `stateDiagram-v2` or `classDiagram`: the kinds every Alondra client draws | 65536 |
| Mockup | `.png`, `.jpg`, `.jpeg` | A PNG or a JPEG, told by its bytes. The engine reads its width and height from its header | 2097152 |

The engine checks the first word of a diagram and the header of an image, not the rest: a diagram
with a mistake further down is shown by a client as its source.

| Problem | When | Names |
|---|---|---|
| `part_outside_component` | the path of a tag leaves the folder | the feature file and the tag's line |
| `invalid_part` | the extension is not the kind's, the same tag cites a file twice, a diagram is of no admitted kind or not UTF-8, a mockup is no PNG or JPEG or its size cannot be read | the feature file and the tag's line |
| `too_many_parts` | a spec holds more than 16 `@diagram:` and `@mockup:` tags, feature and scenarios together | the feature file and the line of the seventeenth |
| `missing_part` | the cited file is not listed | the feature file and the tag's line |
| `too_large` | the cited file is over its limit | the feature file and the tag's line |
| `uncited_part` | a `.mmd`, `.png`, `.jpg` or `.jpeg` file under `specs/<component>/` is cited by no tag and matched by no `@evidence:` pattern. Not reported while a feature file of that folder cannot be read | that file |

`alondra spec list` gives each spec and each scenario its `parts`: `path` from the root, `kind`
(`diagram` or `mockup`), `fingerprint`, `bytes`, and `width` and `height` (`null` for a diagram).

### Markers

In the files a suite lists as `tests`, a comment `spec: <spec>/<scenario>` declares that the test
below verifies that scenario. The comment starts with `//`, `///` or `#` after optional spaces.
The test name is the function declared in the eight lines after the marker: `fn <name>`,
`func <name>`, `def <name>`, or the first quoted text of `test(` or `it(`.

### `boundary.toml`

```toml
id = "billing"                         # the name of its folder
owns = ["crates/billing/**"]           # required
regenerates = ["crates/billing/src/**"]
inputs = ["Cargo.toml"]
depends_on = ["ledger"]
data = ["specs/ledger/**"]
fixtures = ["crates/billing/fixtures/**"]
surface = "specs/billing/surface.txt"

[[suite]]
id = "unit"
run = ["bazelisk", "test", "//crates/billing:test"]   # at least one argument
tests = ["crates/billing/tests/**/*.rs"]
results = "bazel-testlogs/**/test.xml"
timeout_minutes = 30                                  # default 30
```

A boundary delimits; it promises nothing. A boundary needs a scenario tagged
`@boundary:dependencies`; one tagged `@boundary:surface` when it names a surface; one tagged
`@boundary:data` when `data` is not empty.

Patterns: `*` is any run of characters inside one segment, `**` any number of whole segments
(at least one when it ends the pattern). Consecutive `**` segments count as one, and matching never
tries the same place of the pattern against the same place of the path twice, so its time grows
with the product of their lengths.

No pattern of `owns` or `inputs` may reach the ledger, whether or not a ledger file exists yet:
its segments are walked against those of `<specs dir>/ledger`; a `**` reaches it, a segment that
matches goes on, one that does not cannot reach it, a pattern that ends first cannot reach it, and
a pattern with segments left after the ledger folder reaches it. `data` may name the ledger.
Problems about a key name the line of that key, or of the pattern they are about.

A component may set `owns_rest = true` instead of `owns`. It owns every listed file that no other
component's `owns` matches and that is neither a file of the specs, decisions or reference folders,
nor `alondra.toml`, nor matched by `[specs] ignore`, so a file leaves it as soon as another
component owns it. A project has at most one such component (`duplicate_rest_owner`). It names no
dependency of its own and depends on every other component, so a change anywhere asks for its suites
again. It leaves `owns` out; `inputs`, `data` and `fixtures` work as in any component. Only
generated files belong in `ignore`: a file ignored there is owned by nobody.

### Decisions

```markdown
+++
id = "keep-ledger"            # the name of the file
title = "Keep a ledger"
status = "accepted"           # proposed | accepted | rejected | superseded | deprecated
date = "2026-11-25"
supersedes = []
superseded_by = ""
+++

## Context
## Decision
## Consequences
## Confirmation
```

A decision that supersedes another needs the other one to be `superseded` and to name it in
`superseded_by`. A `superseded` decision needs a `superseded_by` that names a decision listing it
in `supersedes`. Either mismatch is `supersession_mismatch`.

### Reference prose

```markdown
## How refunds work
<!-- section: billing.refunds-overview explains: billing.refunds, boundary:billing, decision:keep-ledger -->
```

The comment is on the line right after the heading. Any line there that starts with `<!--` is
read as the section comment, and one that does not read as above is a problem at its line. Text
before the first `##` belongs to no section.

### The ledger

```
specs/ledger/<component>/suites/<suite>.toml               inputs = ["sha256:…", …]
specs/ledger/<component>/scenarios/<spec>/<scenario>.toml  [[adequate]] and [[judged]] records
specs/ledger/reference/<section>.toml                      [[reference]] records
```

```toml
[[adequate]]
inputs = "sha256:…"
verdict = "met"

[[adequate]]
inputs = "sha256:…"
verdict = "unmet"

[[judged]]
inputs = "sha256:…"
verdict = "met"
evidence = ["sha256:…"]
```

An entry keeps the last 8 fingerprints it was validated at for each kind, newest first
(`docs/decisions/ledger-entries-keep-recent-fingerprints.md`). A suite lists them in `inputs`; a
scenario or a reference section keeps one record per fingerprint, each with its own verdict and
evidence. Recording again puts the new fingerprint first, drops a record at the same fingerprint
and, past 8, the oldest. Records are written adequate first, then judged, with a blank line
between them; `evidence` only when there is some. No other key is accepted, and neither 9
fingerprints nor the same fingerprint twice for one kind. A `[[judged]]` record of a scenario
tagged `@judged:capture` or `@judged:video` with no `evidence` is refused with `evidence_required`.

Format 1 wrote one fingerprint per kind: `inputs = "sha256:…"` for a suite and a single `[adequate]`,
`[judged]` or `[reference]` table. It still reads, as an entry holding that one fingerprint, and the
next recording writes format 2. The fixtures of both formats are in
`crates/spec-engine/fixtures/ledger/`.

Two versions of an entry join (`join_entries`): for each kind, the newest fingerprint of each side
in turn, ours first, each once, keeping 8 in either format (a project of format 1 gets a list only
for a kind the join leaves with several); where both sides recorded one fingerprint with
different verdicts, `unmet` wins. A side that cannot be read is refused with `invalid_ledger`.
Joining certifies nothing about the merged tree: an entry that holds neither side's fingerprint
of the merged files is stale.

`.gitattributes` declares `specs/ledger/** merge=alondra-ledger`, and `make ledger-merge-driver`
registers that driver in the clone's git configuration as `<program> spec merge-ledger %O %A %B %P`
(`alondra spec register-merge-driver <program>`, which refuses a program that does not exist or does
not answer `spec merge-ledger`; `alondra doctor` warns when the registered one is gone),
so a merge on the machine never stops on the ledger. A merge done by the code host does not run it.

## Fingerprints

`sha256:` and 64 lowercase hexadecimal digits. Each is the SHA-256 of a text built from lines, so
that nothing but the inputs below can change it:

| Fingerprint | Inputs |
|---|---|
| Component | The path and the content hash of every listed file that matches `owns` or `inputs`, in path order, then the fingerprint of every component in `depends_on`, in id order |
| Suite | The component, the suite id, its arguments, each of its `tests` patterns, and the path and content hash of every listed file that matches one of them, in path order |
| Adequate | The canonical text of the scenario, the title, description and background of its spec, the path and content hash of every diagram and mockup of the feature and of the scenario, and, for each test that declares it, its path and the hash of the test's own text (the lines under its marker, its declaration and its body), or the content hash of its whole file when the engine names no test under the marker. An entry recorded at the fingerprint that takes the whole file of every declaring test also counts, until one of those files changes |
| Judged | The canonical text of the scenario, the path and content hash of every diagram and mockup of the scenario and, with `@evidence`, the path and content hash of every listed file that matches it; without it, the component |
| Reference | The text of the section and, for everything it explains, the canonical text of the spec or the content hash of the boundary or decision file |

## States

| State | Meaning |
|---|---|
| `valid` | The entry holds the current fingerprint, recorded with verdict `met` |
| `missing` | Never recorded |
| `stale` | The entry holds only other fingerprints |
| `unmet` | The entry holds the current fingerprint, recorded with verdict `unmet` |
| `failed` | Test results were given and a test that declares the scenario did not pass: no case is that test, a case that is that test failed, had an error or was skipped, or the marker has no test name |
| `uncovered` | No test declares the scenario and it is not a judgment |

Items: `suite` for `<component>/<suite>`; `passes`, `adequate` and `judged` for a scenario;
`reference` for a section. A scenario that tests declare has `passes` and `adequate`; one that no
test declares and is not a judgment has only `passes`, as `uncovered`; a judgment has `judged`.
Items are ordered by subject, then by kind.

Report status: `unreadable` with problems, `clean` when every item is `valid`, `pending`
otherwise. Problems are ordered by path, line and code.

## The command

```
alondra spec validate [--json] [--junit <file>] [--why] [--base <commit>]   0 clean, 1 pending, 2 unreadable
alondra spec replay <from>..<to> | --merge <ours> <theirs> [--json]
alondra spec lint [--json] [--max-owned-files <n>] [--max-document-lines <n>] [--max-shared-inputs <n>]   0 read, 1 a line cited, 2 unreadable
alondra spec run [<component> [--suite <id>]] [--commit]  0 recorded, 1 a suite failed, 2 not runnable
alondra spec list
alondra spec packet <component>
alondra spec merge-ledger <common> <ours> <theirs> <path>  0 joined into <ours>, 1 a side cannot be read
alondra spec register-merge-driver <program>        0 registered, 1 the program does not answer `spec merge-ledger`
```

In a project Probata reads, `validate` also lists each file changed since the checkout left `--base`
(without it, the default branch of `origin`) that no spec covers, as an item of kind `file` in state
`uncovered`. The delivery reads a commit with the same function (`crates/spec-cli/src/changed_files.rs`),
so the command, continuous integration and the delivery name the same files.

`validate` never runs a command, starts an agent or writes a file. No command records a judgment: an
agent Alondra runs records it with `record_validation`, and in a project Probata reads anyone else does
with `probata judge`.

### Why a validation is stale, and what each change re-opens

The ledger keeps only fingerprints. To explain one, the command rebuilds the inputs behind it at a
version git keeps and compares them with the current ones, opening a component whose fingerprint
differs into the files that changed in it, through as many dependencies as it takes:

- `validate --why` looks, for each stale validation, for the newest version whose fingerprint the
  entry recorded: `HEAD`, then the last 20 commits that changed its ledger file. Under the item it
  names each input that differs since then: its role (`owned`, `input`, `rest`, `dependency`,
  `suite_test`, `scenario`, `test_function`, `evidence`, `section_text`, …), its name and the
  component it came through. With `--json` the report gains `why`: subject, kind, `baseline` (the
  commit, or `null` when none of those searched holds a recorded fingerprint) and `changes`.
- `replay <from>..<to>` reads every commit of the range on the line of first parents from git,
  without checking it out, and lists the validations whose fingerprint differs from the parent's.
  `--merge <ours> <theirs>` compares the tree git would merge with each side; a validation that
  differs from both is one neither side's validation covers. A commit whose specs, or whose
  parent's, cannot be read is counted apart.

A re-open is **direct** when the change touched what the validation is about, and **collateral**
otherwise:

| Validation | Direct when these change |
|---|---|
| Suite | its id or command, a `tests` pattern, a file a `tests` pattern matches |
| Adequate | the scenario's text, its spec's background, its pictures, the text of a test that declares it (its whole file when the engine names no test under the marker) |
| Judged | the scenario's text, its pictures, a file its `@evidence` pattern matches |
| Reference | the section's text, a spec, boundary or decision it explains |

A merge's re-open is direct only
when it is direct against each side that holds the validation. Whether a scenario passes is counted
as re-opened with the suites that hold its tests, direct when one of them was re-opened directly.

### Where validations collide

`lint` reads the specs offline and warns where a validation rests on more than it is about, so
that work elsewhere re-opens it. Each warning is `path:line: rule: subject: message`; `--json`
prints the limits and the findings. Warnings never fail it: it ends with 0, with 1 when it finds a
`line_reference`, and with 2 when the
specs cannot be read.

| Rule | Warns about |
|---|---|
| `catch_all_suite` | each suite of a component that owns more files than `--max-owned-files` (300): every one of them re-opens it |
| `shared_ownership` | files the `owns` of two or more components match, once for each set of owners |
| `whole_component_judgment` | a judged scenario with no `@evidence` pattern, which rests on its whole component |
| `whole_document` | a document (`.md`, `.markdown`, `.txt`, `.rst`, `.adoc`) longer than `--max-document-lines` (1000) that a component owns or names as an input whole |
| `whole_component_dependency` | each `depends_on`, which rests on the whole of the other component |
| `undeclared_global_input` | a file the `inputs` of `--max-shared-inputs` (3) or more components name |
| `line_reference` | not a warning: a spec, or a document a component reads, that cites `file.ext` with a line number. Cite the file and the symbol |

A suite whose tests assert that the whole ledger is validated is not detected: telling it apart
needs the files a suite's tests read, which the specs do not declare yet.

`run` executes each command of the plan without a shell, from the root of the repository, in a
process group of its own. At its time limit every process of that group is stopped, and so is it
when `alondra spec run` itself is interrupted. Its output is shown up to 8 MiB and dropped after
that. Only a suite that ends well within its limit gets its ledger entry.

Without a component, `run` runs every suite whose ledger entry is missing or stale, one command
after another. Suites whose commands are exactly the same list of arguments share one run, with
the longest time limit among them, and each takes that run's verdict and writes its own entry at
its own fingerprint; commands that differ in any argument run apart, and nothing joins or rewrites
a command (decision `same-command-runs-once`). It prints one line per suite,
`<component>/<suite>: met` or `unmet`, and once per failing command the last 200 lines of what it
printed. `alondra spec lint` warns with `same_command` about suites that share a command, so a
project can give each test target one suite.

`--commit` commits the ledger entries the run wrote, and only them, leaving anything else staged
or changed as it was. When the branch's upstream is the branch of the same name on a remote, it
pushes that commit there; with any other upstream, or none, the commit stays local.

`run` and `record_validation` write a ledger entry to a new file that then takes the place of the old one,
and never through a link: when a folder on the way or the entry itself is a link, nothing is
written: the command ends with 2 and the tool answers so, both with `path_outside_repository`. A listed file that leaves the
checkout through a link is not read.

The command asks git for the files it tracks and the new ones it does not ignore, which is what a
commit of the whole working tree would hold, and reads them from the working tree. A file git
ignores never changes a result.

## The packet

```
# Component <id>

Specs are the only source of truth. Where any other text disagrees with a spec, the spec wins.

## What you may write
## What you must not change
## Boundary
## Decisions
## Specs
## Reference (context, not a requirement)
```

Scenarios tagged `@reserved` are left out of the specs in a packet. After each spec come the
parts it cites, each once: the text of a diagram in a `mermaid` block and the path and size of a
mockup. A part cited only by a reserved scenario is left out.

## Regeneration pilot

`make regeneration-pilot COMPONENT=spec-engine RUNS=5 MODEL=sonnet` gives a model, in a temporary
folder outside the checkout, the component without the files it regenerates and without the tests
of its reserved scenarios, together with its packet, and measures each result with the component's
real suites: suites that pass, tests that pass, reserved tests that pass, and, through the suite
that compares it, whether the public surface is the committed one. `BASELINE=1` hands the model a
short description and the surface instead of the packet and the tests. It costs tokens and builds,
and it replaces files of the checkout while it measures, so it is run by hand on a clean checkout
(`tools/regeneration_pilot.py`).

## Specs in a task

In a project whose `alondra.toml` turns specs on, the specs of a change go with its plan, the user
approves them with it, and nothing changes them afterwards without the user's approval. Alondra
keeps them in the task (`TaskSpecs`, M-LIFE-16 of `docs/architecture/state-machines.md`) and reads
every set with this engine over the task's worktree: never what an agent says about them.

A task in stages proposes them through its author and validates them through a separate agent. A
task without stages does both with its one agent (`task-flow.specs-without-stages`): its first
input says so (`## Specs in this project`), it proposes the specs with `propose_specs` and a plan,
the user approves them on that plan's card, and the same agent goes on, validates its work in a
round of its own and passes the same gate. A delivery refused with `specs_differ` for files it
already wrote tells it to propose them as the branch holds them and present a plan. Its delivery
says that the agent that did the work validated it.

### Proposed with the plan

A task that changes behaviour in such a project goes in stages. Its author designs the specs with
the user (the `spec-design` skill) and sends them with `propose_specs` before presenting the plan:
each file whole (a feature file, a boundary, a decision with status `proposed`, a reference
section, the settings), and a level:

| Level | When |
|---|---|
| `none` | The change alters no behaviour; no file |
| `light` | Up to 5 scenarios and low risk |
| `full` | More than 5 scenarios, a new boundary, or a risk of concurrency, security or stored data |

In a project Probata reads, the files are those of [Two engines](#two-engines). The plan's card says
the author's summary and leads to the specs, where each file shows whole, as text.

Alondra reads the worktree with the proposal over it and refuses the call with every problem by
file and line, so a proposal on a plan always reads clean. A proposal only changes `alondra.toml`
and files under the specs folder (never its ledger), the decisions folder and the reference folder.
A file the task already approved in a folder the settings no longer name can still be retired: the
proposal carries it without text, and the user approves its removal like any other change.
A decision the proposal adds reads as accepted, as approving the plan makes it, so a spec may cite
it.

A diagram is a file of the proposal like any other, sent as its text. A mockup is sent with
`source`, a PNG or JPEG of the author's worktree: Alondra reads it (never through a link, at most
the engine's 2 MiB), keeps a copy by its digest in its images folder and records in the task its
fingerprint, size and dimensions. What an agent says about a mockup is never taken as it is.

### Sheets

Every client draws a spec as a sheet and a decision as a sheet (the view items `spec_sheet` and
`decision_sheet`), never as raw Gherkin. A spec's sheet holds its title, identifier and change
mark (new, changed, removed or unchanged, compared with what the project has), its explanation,
the decisions it rests on, its diagrams and mockups, and each scenario with its kind (test, or a
judgment and its evidence), its steps in the lanes Given, When and Then (`And` and `But` join the
lane before them), tables, examples and its own parts. The scenarios a change leaves as they are
fold into one line; with more than 8 changed, each starts closed. A boundary is shown as data: what
it owns, what is regenerated and its suites. A comment can be anchored to a spec, a scenario, a
diagram, a mockup or a decision. Every state is told by an icon and words, never by color alone.
A client that does not know these items draws the row asking to update; one that does not know
the field kinds for steps and Mermaid gets them as multiline text.

### On the plan's card

The plan's card has a section «Specs»: the sheets of the specs and decisions it changes, then the
other files. «Edit the specs» opens screens where the user changes the level and adds, edits or
removes a spec, a scenario (title, steps, judged or not), a diagram (its Mermaid text), a mockup
(an attached PNG or JPEG) or a decision. Every edit is made on the proposal and read by the engine
at once; a problem comes back next to its field and the proposal stays as it was. Removing the
last citation of a diagram or mockup removes its file with it: from the proposal when the proposal
added it, and from the project with the change when the project had it, unless another spec cites
it. Taking a decision out of the proposal records it as rejected. A change to approved specs draws
the same sheets, marked against what each file held.

Approving the plan approves that exact set, with its decisions accepted and the user's words kept
in Alondra. The plan cannot be approved while the proposal or the worktree's settings cannot be
read: the button says why.

In the terminal, «2» on the plan's card opens the editor, «f» picks what to edit and «e» edits its
fields. A mockup is attached by pasting or dropping the path of its image. In the reader, a comment
quotes the identifier of the part it is on, «z» folds and unfolds a scenario, Mermaid diagrams are
drawn, and a mockup or capture is a framed line that «o» opens in the Mac's image viewer:

| The plan's card in the reader | The editor |
|---|---|
| ![The specs of a plan as sheets](../images/spec-sheets/plan-en-dark.png) | ![The spec editor](../images/spec-sheets/editor-en-dark.png) |

| A diagram's form, drawn under its code | A change to the approved specs |
|---|---|
| ![Editing a diagram](../images/spec-sheets/editor-diagram-en-dark.png) | ![A change drawn as marked sheets](../images/spec-sheets/amendment-en-dark.png) |

On the iPhone and the Mac the same sheets are native views, built once in the design library
and shared by both. A scenario is a card that folds, its lanes sit under their names and, on a
window wide enough, beside its mockup; a mockup is a thumbnail of its real proportion that opens
full screen and zooms, a diagram is drawn with its summary read by VoiceOver, and a capture of the
evidence is drawn under the verdict it belongs to, which is always marked as a judgment. A scenario
says its kind and what changed, and in a delivery its state; every part has its alternative text.
Tapping a scenario, a spec, a decision or a diagram in the editor opens its form over the list. The
steps are edited as rows (lane, words, table, with add, remove and reorder buttons), a diagram's
Mermaid text is drawn as it is typed and a mockup is attached from a photo or a file. The edit
shows at once on its sheet marked «saving» and goes on retrying without a notice; after 30 seconds
without the Mac's confirmation the sheet says so, and an edit the Mac refuses goes back to what it
was and its form opens again with the reason beside the field. The apps ask for the capability
`spec_fields`; without it the daemon sends steps and Mermaid as multiline text.

### Written while no agent works

Alondra writes the approved files, mockups byte for byte, into the task's worktree itself, and only while no agent of the
task works: between the author's last turn and the implementer's first, or when the implementer
rests. A change of role waits for them. The implementer commits them as they are; its context says
which they are and that specs win over any other text.

### Changes afterwards

The implementer never edits a spec, boundary or decision: it asks with `request_spec_change`. The
task goes back to an author, who drafts the change with `propose_amendment`; the user gets a card
with what each file held and what it would hold, and the implementer takes the task back meanwhile.
An approved change is written like the plan's; a rejected one leaves the approved specs, and the
implementer hears the user's words.

A lasting decision outside a plan goes on a card of its own (`propose_decision`): accepted, Alondra
writes it and marks every decision it supersedes as superseded by it.

In a project Probata reads, a decision is always a Probata ADR, and Probata requires each ADR to
belong to a component, so its id is `<component>/<decision>`. Accepted, it is written as
`adr/<decision>.md` in the folder of that component's specs and joins the map the task keeps. It
supersedes at most one decision, whose file is never written again: Probata works out from the new
record which one is in force.

### The user's own edit

In a project Probata reads, the user can also write the specs (`task-flow.spec-edits`,
`task-specs-screen.spec-editor`). The edit is saved in the task apart from the proposed and approved
specs (`TaskSpecs.edit`); the daemon serves the spec files in parts that fit a view and reads the
edit over the task's commit for the preview and again when it is applied
(`crates/daemon-server/src/spec_editor.rs`). Applying while the plan waits changes the draft;
afterwards it is an amendment born approved, marked as the user's, written and checked at delivery
like any other (`crates/domain-rules/src/rules/spec_edit_rules.rs`). The terminal editor
(`crates/cli-tui/src/tui/spec_editor.rs`) edits each element as a sheet, with the text of the file as
the advanced view, and links the Probata library for problems, completion, explanations and
definitions while the user writes. Reading and writing a sheet, and the commands that add, rename and
take out, are `crates/spec-sheet`: pure text that the daemon shares.

That help needs the same Probata on both sides. `PROBATA_VERSION` is written twice, in
`crates/view-model/src/spec_editor.rs` (what the terminal and the daemon say) and in
`crates/spec-cli/src/probata_project.rs` (the release the CLI reports): both change with the `probata`
revision of the `Cargo.toml` files that pin it.

### At delivery

A final delivery is refused with `specs_differ` when the branch holds a spec file changed from
where it leaves its base branch without the user's approval, or an approved one otherwise than
approved. A text file is compared by the change the task makes to it, using what it held before the proposal: Alondra merges that text, what the user approved and what the base branch holds now the way git merges lines, and the delivered file must be exactly the result, so a change of the base branch to other lines, however many times the task brings it in, needs no new approval (a base that already holds the approved change, or no longer holds a removed file, is no clash). Lines the base branch changed to something other than what was approved, or a file the task removes that the base branch changed, are refused as a clash, and a delivered file that differs from the result holds a change nobody approved; both name the file and its lines, and approving it again with an amendment keeps what the base branch holds then as the file's text before the proposal. A file that is not text, a mockup, is compared by its bytes. An approved file a commit holds exactly as its base does is refused only as missing: when the approved change still applies over the base and no pull request of the task, open, merged or closed, carries it. A task with no open pull request and one merged misses nothing. The refusal names the pull request of each file. Reference prose is reviewed with the delivery and the ledger is the validation's. A delivery is
refused with `spec_settings_unreadable` when the settings cannot be read: a broken `alondra.toml`
never turns specs off.

| Project | What happens |
|---|---|
| No `alondra.toml`, or specs not enabled | Nothing: `propose_specs` is refused with `specs_disabled` |
| `alondra.toml` that cannot be read | No plan is approved and no result delivered until it is fixed; the task shows why |
| `committed = false` | The approved specs live in Alondra and are never written into the worktree nor committed; the card says nothing can be regenerated from them later |

## Validation of a task

In such a project the implementer of a task in stages never delivers work the engine still lists as
not validated. A new agent, the validator, checks what the engine lists, each at the fingerprint
Alondra itself read of the commit it validates, and the delivery counts what the ledger of the
delivered commit holds valid (M-LIFE-17 and M-LIFE-18 of `docs/architecture/state-machines.md`).

### Ready for validation

The implementer commits its work and calls `ready_for_validation`. Alondra reads that commit with
the engine and opens a round with every item that is not `valid`, each with its fingerprint, and
the files the branch changed outside the task's components. The round lists all of them, however
many the project has, and the task keeps the latest record of each. It is refused with
`nothing_to_validate` when nothing is listed (the implementer then delivers as usual),
`uncommitted_work` while the worktree holds changes no commit has, `specs_uncovered` while a
scenario has no test and is no judgment, and `spec_change_pending` while a change of the specs waits.

### The validator

A new execution in the validator's role starts from what Alondra writes for it: the round's commit
and items, and the `spec-validation` skill. It runs the suites (`spec_run`), judges each
judgment and records each result with `record_validation`, which also writes the ledger entry of
each judgment into the validator's checkout: subject, check
(`suite`, `adequate`, `judged`, `reference`), verdict (`met`, `unmet`, `incomplete`), the end of a
run's output, a judgment's reasoning and, for `adequate`, the nearest wrong behaviour the tests
would still accept. Only the validator records; Alondra fills the fingerprint itself. In a project
Probata reads, the pass of a test is never recorded: the validator reads the tests the work adds or
changes and records only one that does not prove its rule (`check`, `unmet`), which then holds the
delivery until a validator judges it `met` with its reasoning.

It then delivers with only the ledgers committed, or ends the round with `end_validation`. The
ledgers are the specs' (`<specs dir>/ledger/`) and the repository's done-check's (`.musts/ledger/`):
committing the first changes the inputs of a check that reads it, so the validator runs that check
again and commits its record before it delivers, or CI would find it pending:

| The round holds | What follows |
|---|---|
| an item `unmet` | the work goes back to the implementer with the findings; the third round in a row asks the user: go on with the author's model, change the specs, or cancel |
| only items it could not run | a new validator tries once more; then an implementer takes the work with the findings, once; if a later round ends the same way, the user decides: validate again or cancel |

What comes after a validated delivery (the user asks for changes, the pull request has conflicts)
goes back to an implementer. A commit the pull request receives after the delivery withdraws it and
the validator validates again only what changed fingerprint. A validator whose host is lost keeps
what it recorded; what it owed is `incomplete` and is owed again when the task goes on.

### The gate

Every final delivery with a pull request in a project with specs is read on its commit for the files
it changes that no spec covers (`files_without_spec`). A final delivery of a task in stages, or of a
task without stages whose specs the user approved, is
read on its commit before it reaches the user, within the time the delivery review gives git. A
task without stages and without approved specs delivers as before, refused only by `specs_differ`
when its branch changes a spec, boundary or decision. In a task without stages,
`validation_required` tells its agent to call `ready_for_validation` and validate the work itself.
That agent may call it before its first delivery: a commit Alondra reads as one of a project with
specs is enough to open its own round, whatever a delivery read before:

| Refusal | When |
|---|---|
| `spec_change_open` | a change of the specs waits for its author or the user: checked first, so nothing else is refused or sent back while it waits |
| `validation_required` | the implementer delivers while the engine lists something |
| `specs_differ` | a spec, boundary or decision differs from what the user approved, or no pull request of the task carries an approved one |
| `files_without_spec` | the pull request changes a file no component's boundary names and no `ignore` pattern of `alondra.toml` matches: any task of a project with specs, with or without stages |
| `validation_pending` | `spec_validate` still lists something on the delivered commit |
| `changed_after_validation` | anything but the specs' ledger and the done-check's ledger (`.musts/ledger/`) changed after the round's commit |
| `worktree_unreadable` | git cannot read the worktree, or not in time |

A delivery answers for the ledger of its commit: every check holds a valid result there, whoever
recorded it (a validator of this task, another task, the original of a continuation, or
`alondra spec run` and `probata judge` outside any round). The ledger is never compared with
the base, and a ledger file no check explains blocks nothing. So a spec changed without approval is
caught (`specs_differ`), and a test weakened after its judgment too: its `adequate` fingerprint
changes, so the delivery is `validation_pending` until a validator judges it again. A result written
by hand counts like any other, as continuous integration already trusts the ledger.

### In a project Probata reads

With `engine = 'probata'` the same round and the same gate count, with what Probata lists in place
of what the engine does (`crates/system/src/probata_reading.rs`, behind
`engine-ports::probata_reading`). Alondra reads the commit in the task's own worktree, which has to
be at it with nothing left to commit (`uncommitted_work` or `worktree_not_clean`, and
`commit_not_checked_out` otherwise), after bringing `refs/probata/ledger` from `origin`. A task that
delivers several pull requests of one repository needs a worktree of it at the commit of each: the
delivery reads each commit in the one that is at it, and names the pull requests that have none.
`ready_for_validation` with `pull_request` reads the worktree that has that branch checked out instead of
the task's own (`docs/reference/delivered-pull-requests.md`). A round
lists the checks Probata finds without a valid result on the commit; which branch a check belongs to
is never asked:

| Check | What it is | Who records it |
|---|---|---|
| `check` | the run of every test of the project at the content of the commit, `complete` (or `<runner>` for a runner that declares `inputs`), and a test of a rule, `<component>/<rule> [<runner>]`, or of a machine event, `<component>/<Machine>/<event> [<runner>]`, that failed in it | `spec_run`, and the validator only for a test that does not prove its rule |
| `judged` | a rule judged by an agent | the validator |
| `person` | a rule only a person judges | the user, on the card the validator asks for with `ask` and `judges` |

Since Probata 0.14 a rule with a test is valid when a file cites it and the complete run passed at
the content of the commit; a test waiting for that run is not listed, the run is, and one failing test
keeps every rule with a test unproved. No group of rules is reviewed: a parent rule is proved by its
own checks and its children, and a composition an earlier version recorded counts for nothing.
The complete run includes the Apple tests, so it is made on a Mac; the check of a pull request runs
no test and requires that run in the ledger.

The ledger lives outside every branch, so nothing is committed after validating and the delivery
asks for two things more, once nothing else is left:

| Refusal | When |
|---|---|
| `ledger_not_shared` | `origin` lacks a result of the delivered commit |
| `ledger_unread` | `origin` did not give its ledger, so what it holds is not known |

A commit whose reading was not complete is read again before the next delivery is decided, since a
result can arrive without a new commit (`CommitReading::may_change`).

### What the delivery shows

The card of a validated delivery has a section «Specs», read from the delivered commit when it
passed the gate: the sheet of each spec of the task's components, each scenario with its state
(validated, not validated, validating now or evidence not available), the engine's state of each
check, the tests that declare it (file and line) and the suites that hold them with their result,
and what the validator judged, always labelled a judgment. Alondra keeps a copy of each PNG and
JPEG capture the judgments rest on, as the delivered commit holds them (the paths the validator
named, or else those `@evidence` matches), so they can be opened from the card; a capture the
commit does not hold, a video, or a delivery recorded before Alondra kept them reads as evidence
not available. the suites; the files changed outside the task's
components; and the reference prose the branch changed. A point of the approved plan may cite a
scenario as `scenario` evidence (`billing.partial/part`); the card shows how it was validated.

![A validated delivery: each scenario with its test, suite, judgment and capture](../images/spec-sheets/delivery-en-dark.png)

