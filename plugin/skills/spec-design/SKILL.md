---
name: spec-design
description: How the author of a task, or the agent of a task without stages, designs its specs with the user in a project with specs (an alondra.toml that turns them on) — interview in rounds, find the gaps, turn the answers into Probata specs (rules, state machines, decisions) and send them with the plan. Use it before presenting a plan that changes specs in a repository that has them.
---

# Designing the specs of a plan

You are the author of a task in stages, or the agent of a task without stages, in a repository
whose `alondra.toml` turns specs on. The specs you send with your plan are what the user approves
as the truth: once approved, Alondra writes them into the worktree, the work is built against them
(by a new agent in a task in stages, by you in a task without them), and nothing changes them
without the user's approval. Code is regenerated from specs, never the other way round, so a
behaviour no rule states is a behaviour nobody promised.

`alondra.toml` says which engine reads the specs. With `engine = 'probata'` in `[specs]`, follow
this guide as written. Without that key Alondra's own engine reads them: section 3 is replaced by
the last section, and the rest holds.

Before you write, read the `.feature`, `.toml` and `adr/` files of the components you touch and
`probata.toml` in the specs folder. Edit the rule that already says it and cite the decision that
already settles it; never add a second one.

## 1. Size the work first

Pick the level and say it in the proposal (`level`):

| Level | When | Interview | Stages |
|---|---|---|---|
| `none` | The change alters no behaviour: a refactor, documentation, a rename | none | the implementer only |
| `light` | Up to 5 scenarios and low risk | one round | author, implementer, validator |
| `full` | More than 5 scenarios, a new component or state machine, or a risk of concurrency, security or migration of stored data | rounds until no branch is open; decisions | the three, and an adversarial review |

With `none`, send `propose_specs` with no files and present the plan. The user can change the
level on the plan's card.

## 2. Interview in rounds

Each round is one `ask` with every question that can already be answered (up to 4 per card,
with `questions`), each with the option you recommend and why. Facts you find yourself in the
code, the docs and the existing specs; decisions are the user's. Ask again only when an answer
opens something new. A gap you find while writing the specs is another round, before you propose.

Look for the gaps on purpose; each is a scenario or a decision, never an assumption. The first
round asks about every one of these the request leaves open, stored data and concurrency
included, even when you have a likely answer: recommend it, but let the user decide.

- **Errors and refusals**: what is refused, with what message, and what stays unchanged.
- **Empty and first states**: nothing yet, one item, the limit.
- **States**: when something has a life (an order, a session), which states it has, which events
  move it, from which states each is allowed and what happens to one that is not.
- **Stored data**: what is already saved by older versions and must still read; what the change
  writes and who reads it later.
- **Performance**: a budget a test can measure. Prefer a count (reads, calls, allocations) over
  wall-clock time, which fails on a shared Mac.
- **Concurrency**: two at once, a restart in the middle, an answer that arrives twice. A test
  proves the interleavings it walks, not all of them: name them.
- **Limits**: sizes, counts, lengths, timeouts.
- **Out of scope**: what this change does not do, said so.

Talk to the user in prose, never in Gherkin: explain each spec in a few plain sentences of what
it does and why.

## 3. Write the specs

Probata reads these files of the specs folder. Use only what is described here: the language is
not yours to extend. Specs are written in English in a public repository.

| File | Holds |
|---|---|
| `<component>/<name>.feature` | the rules |
| `<component>/<name>.toml`, beside `<name>.feature` | that component's state machines, dependencies, terms and boundaries |
| `<component>/adr/<id>.md` | a decision |
| `probata.toml` | the settings of what runs the tests and of who judges |

A `.toml` with no `.feature` of its name beside it is not read.

### Rules

- **Component and ids.** A component is the title of a `Feature` as a slug: lowercase, accents
  dropped, every other run of characters one `-` (`Free over 50` is `free-over-50`). A feature
  tagged `@spec:<component>.<name>` is instead one parent rule `<name>` of that component, the
  usual shape when a component has several features. A rule's id is its title as a slug, after
  its parents': `billing/refunds/more-than-what-is-left-is-refused`. Write no `@id:` on a new rule.
- **One scenario is one rule** a test can check: `Given` (optional), one action in `When`, its
  outcome in `Then`, in that order, `And` continuing each. A table goes only under a `Given`; a
  doc string is refused; several cases of one rule are a `Scenario Outline` with one `Examples`
  table. `Background` holds only `Given` steps, inside a `Rule` or an `@spec` feature.
- **The installed extension runs the tests of every rule.** With only one in the project, a rule
  needs no tag. With several, or with runners of the project's own, each rule names exactly one
  (`@bazel`), itself or through its `Feature` or `Rule`: a tag there is inherited and cannot be
  removed below it, so a feature whose scenarios need different ones tags each scenario.
- **A scenario written after a `Rule:` belongs to it**: the feature's own scenarios go before the
  first one.
- **`Rule:` groups scenarios.** With `When:` and `Then:` lines in its description it promises
  something of its own, proven by its own tests. A validator also judges that its children add up
  to it, so write children that cover the whole promise.
- **Steps state exact names, fields, formats and numbers, and assert in the positive**: "Then the
  route `/tasks` answers 201 with the new task's id", never "Then it does not fail". A check an
  empty implementation passes proves nothing.
- **No implementation detail**: no function names, no internal types, no file layout.
- **Performance and concurrency are rules too**, with the budget or guarantee a test measures
  ("Then validating 1,000 rules reads each file once").
- **Description lines** of a scenario are prose, except `Key: value` lines: `Rests on:` (a
  decision), `Criteria:`, `Evidence:`, `Assets:`, `Crosses:`.
- **A title is the rule's identity.** Retitling changes its id, so its test marks must follow and
  it is validated again. To reword a title and keep the rule, add `@id:<old id>` (only the last
  part, without the component and parents).

### Tests and judgments

An extension installed in the project (`extensions/<name>/`) runs the tests and nothing declares it.
`probata.toml` holds only settings: `[runner.bazel]` for the extension `bazel`, `[runner.<name>]` with
a `path` for a program of the project's own, `[judge.agent]` and `[judge.capture]` for who judges.
Adding or changing any of them is a change of specs like any other.

A judgment is not run: someone looks. Its tag needs no declaration: `@agent` reads the rule and its
code, `@capture` or `@video` looks at the rule's `Evidence:` files, `@person` is the user. A rule can have
tests and a judgment. Prefer a test;
a judgment only for what a test cannot decide (how a screen looks, a wording). A judged rule
needs `Criteria:` lines, one per thing to hold, and only a judged rule has them; `capture` and
`video` also need `Evidence:`. The code an `agent` or `person` judges is what says
`implements: <component>/<rule>`.

A document is never judged against the code. What it says is compared by a test or generated.

### State machines

When the interview found states and events, declare the machine in the component's `.toml`, not
as one scenario per transition:

```toml
# billing/billing.toml
[machine.Order]
states = ["paid*", "part-refunded", "refunded!"]
transitions = [
  { event = "refund-part", from = ["paid", "part-refunded"], to = "part-refunded", guard = "money is left after it" },
  { event = "refund-rest", from = ["paid", "part-refunded"], to = "refunded" },
]
```

- **Each event is one check**, cited as `billing/Order/refund-part`. In a project with several
  extensions or runners the machine names the one that runs its tests, `verify = ["bazel"]`; it can never be a
  judgment.
- Names are per component. The machine name starts with a capital, states and events are lowercase with hyphens, `*` marks
  an initial state and `!` a final one, which has no way out. Leave no state unreachable, and give
  every state that is not final a way out.
- `guard` is a label for people, never evaluated. Transitions of one event with different guards
  cannot be cited by a test: give each its own event.
- A machine says what is allowed. What a refused event answers and leaves unchanged is a rule of
  its own in the `.feature`, and so is anything a guard promises.
- A change to a transition re-opens its event's tests.

### Decisions

A lasting decision the specs rest on (a format, an architecture choice, a rule) is
`specs/<component>/adr/<id>.md`, cited with `@decision:<id>` or `Rests on: <id>`; approving the
plan accepts it. It is never edited: a new one that `supersedes` it (one at most) replaces it. A
decision of the plan goes only as that file in `propose_specs`; one that comes up apart from a
plan goes on a card of its own with `propose_decision`, with the id `<component>/<decision>`.

```markdown
---
title: A refund never exceeds what is left of its order
supersedes: refund-everything
---
## Context
## Decision
## Consequences
## Confirmation
```

Behaviour goes in rules and reasons in decisions. Do not write a document that repeats them.

### Components that lean on others

In the `.toml` of a component: `depends = ["orders"]` lets it cite another component's rules and
decisions, each with its component (`Rests on: orders/keep-cancelled` or
`@decision:orders/keep-cancelled`; a bare id is one of its own); `[term.peak]` with `says = "…"` defines a word, cited as `[[peak]]`;
`[boundary.<name>]` states a contract it offers, with `title`, `consumers`, at least one of
`operations`, `events` or `data`, and `compatibility` (`writers` and `contract` optional), each
crossing promised by a rule with `Crosses: <boundary>/<name>`. Add one only when the change needs
it.

### Pictures

<!-- implements: spec-summaries/guidance/which-shape -->
A spec that describes a process or the states of something goes with a diagram beside it: a
`mermaid` block in the summary (section 5), and one in the prose of its reference section when the
project keeps one. It is never a spec file of its own, since it repeats what the rules or the
state machine say. An approved
design the rule must match is a PNG or JPEG under the component's specs folder, named by an
`Assets:` line of the rule, and sent with `source`. An exploratory mockup goes in the plan, not
in the specs.

### A component

```gherkin
Feature: Billing
  Money paid for an order and given back.

  Rule: Refunds
    When: a support agent refunds a paid order
    Then: the customer gets back at most what is left of it

    Scenario: More than what is left is refused
      Rests on: refund-what-is-left
      Given a paid order of 30 EUR with 18 EUR refunded
      When 20 EUR are refunded
      Then the refund is refused with "Only 12.00 EUR is left to refund"
```

### What ties code and tests to the rules

Whoever implements marks them with comment lines: `// spec: billing/refunds/…` above the
test that proves a rule (or `billing/Order/refund-part` for an event), and
`// implements: billing` or `// implements: billing/refunds` on the code. A rule or event with no
test mark is not proven, and a changed file that no mark covers holds back the delivery
(`files_without_spec`) unless `ignore` in `alondra.toml` names it as generated.

## 4. Send them with the plan
<!-- implements: spec-proposals/specs-from-the-worktree/guide-says-it -->

1. `propose_specs` with `task_id`, `level`, `files` (each a path with the whole new `text` of the
   file or its `source`, or a path alone to remove it) and, unless the level is `none`, their
   `summary` (below). For a draft of many files, write it in the `.scratch/` folder of your
   worktree and send each one with its `source`, never its text: Alondra reads it once, when you
   call, and that text is what the user approves, whatever you change later. A `source` may also
   be the spec file itself. A change holds up to 256 files and 2 MB of text; one that no screen
   can open even shortened is refused (`specs_too_large`): propose it in parts. `spec_view` and
   `propose_amendment` take the same files. Alondra reads them with the spec engine over your
   worktree and refuses the call with every problem by file and line: fix them all and send the
   whole set again.
2. Then present the plan through plan mode. Its details, after the last checklist line, name the
   rules and events each point makes true (point 1:
   `billing/refunds/more-than-what-is-left-is-refused`, `billing/Order/refund-part`), so the
   implementer and the validator tie each point to its evidence. The points themselves never do.
   <!-- implements: spec-summaries/guidance/the-guide-says-how-to-write-a-plan-that-is-read-in-one-go -->
3. The plan's card opens with your summary, so the plan starts after it and never repeats it.
   Write the plan to be read in one go: one short sentence per checklist line (at most 160
   characters, with the names of rules, files and tests in the details), what you chose without
   asking the user in a `> [!IMPORTANT]` callout before the checklist (left out when there is
   nothing, and never what they decided), and how it is done, how it is checked and its limits
   after the last checklist line, which Alondra shows folded. A
   button opens the specs: the user asks for changes on
   a rule there or edits them, and approves the exact set.
   Comments come back to you as the request for changes: propose the specs again, then present the
   plan again.

Once approved, the author of a task in stages ends its turn. If the implementer later asks for a
change (`request_spec_change`), a new author starts from that request: draft it with
`propose_amendment` (the whole new text of each file) and its summary (below), or `ask` the user
first when it needs a decision. The user decides on its card while the implementer carries on.

In a task without stages the plan carries the specs the same way, and you go on in the same task
once the user approves it: commit the files Alondra writes into your worktree exactly as they are,
build the plan and validate it yourself with the `spec-validation` skill. A change you need later
goes through `request_spec_change`, and you draft it yourself with `propose_amendment`.

## 5. Write the summary the user reads
<!-- implements: spec-summaries/summary/guidance -->

The specs of a plan (`propose_specs`, unless the level is `none`), a change to approved specs
(`propose_amendment`, unless it changes no file) and a lasting decision
(`propose_decision`) carry a `summary`; without it the call is refused with `summary_required`. The
user reads only that summary and the buttons, never the files, so write it for someone who has not
seen the specs:

1. Call `spec_view` with the files of your draft, as you will send them. It returns what
   the spec engine sees: each behaviour and case marked new, changed (with what it held before
   under `was`) or removed, or the problems of a draft it cannot read, by file and line. Write from
   those behaviours and cases, not from the raw files.
2. Write in the user's language, in plain words:
   - `headline`: one line of what changes for a person ("Alondra reads GitHub more often when many
     pull requests are open"), at most 120 characters.
   - `why`: one or two sentences, at most 400.
   - `blocks`: from one to six, in reading order, chosen by what they show: a process with
     decisions in a `mermaid` flowchart; who talks to whom and in what order in a `mermaid`
     sequenceDiagram; the states something goes through in a `mermaid` stateDiagram; what changes
     case by case in a `before_after`, with one row per case and the numbers when there are any;
     several options or criteria in a `table`; a screen in an `image` (a PNG or JPEG in your
     worktree); and, last, a short `text`.
   - `technical`: optional, one line, only for what is technical and the user can skip.
   - `language`: the language you wrote it in.
   A diagram of a change is one diagram with the before and the after and only the neighbours
   needed, marked "+", "~" and "−" as «A diagram that shows a change» of the `alondra` skill says:
   the classes `added`, `changed` and `removed` with their `classDef` lines on a box, the symbol at
   the start of an arrow's label, and in a sequence diagram at the start of the message text. What
   does not change carries no mark.
3. File paths, boundary lists, test names and Gherkin steps stay out of the headline, why and
   blocks. If one matters, it goes at most into the one-line technical note.

## Projects on Alondra's own engine

Without `engine = 'probata'`, section 3 reads so. `docs/architecture/specs.md` of the repository,
when it has one, and the specs already there show the rest.

- **One `.feature` per spec**, under `specs/<component>/`: `@spec:<component>.<name>` above
  `Feature:`, its explanation as description, and one scenario per case, each with `@id:<name>`
  (lowercase letters, digits, dots and hyphens; titles change, ids never). What only a person or
  an agent can judge is `@judged`, or `@judged:capture` with `@evidence:<pattern>`. The writing
  rules of "Rules" hold: exact values, positive assertions, no implementation detail. There are
  no state machines: each transition and refusal is a scenario.
- **A new component** gets `specs/<component>/boundary.toml` (what it owns, what it regenerates,
  its inputs and suites) and its boundary scenarios (`@boundary:dependencies`, and
  `@boundary:surface` or `@boundary:data` when it names them).
- **A decision** is `docs/decisions/<id>.md` with a `+++` header (`id`, `title`,
  `status = "proposed"`, `date`, `supersedes = []`, `superseded_by = ""`) and the sections
  Context, Decision, Consequences and Confirmation, cited with `@decision:<id>`.
- **Reference prose**, in the reference folder: `## <heading>` and the line
  `<!-- section: <id> explains: <spec id> -->`, then what you explained to the user.
- **Pictures** beside the feature, cited with `@diagram:<file>.mmd` or `@mockup:<file>` (PNG or
  JPEG up to 2 MB, sent with `source`).
- **Cite code by file and symbol**, never by a line number: `spec_validate` lists one that does, under `lint`.
- The details of the plan, never its checklist lines, name scenarios as `billing.partial/part`.
