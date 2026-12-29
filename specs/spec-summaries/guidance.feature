@spec:spec-summaries.guidance
@decision:what-the-user-decides-opens-with-a-summary
Feature: Agents are told which shape shows a change best
  The skills of the agents say which block to use for each kind of information, that the conclusion
  goes first, and when a pull request deserves a diagram. Example cases run against a real model
  check that an agent chooses a fitting shape and leaves a small pull request without a diagram.

  @id:which-shape @review
  Scenario: The guide gives a shape to each kind of information
    Criteria: it pairs a process with decisions with a flowchart, who talks to whom and in what order with a sequence diagram, the states something goes through with a state diagram, what changes case by case with a before and after, several options or criteria with a table, and a screen with a capture
    Criteria: it asks for the conclusion first, before the block that shows it, in plans, results and specs
    Criteria: it asks for a diagram beside the spec when the spec describes a process or states
    Criteria: it says a plan that goes with specs opens with the summary of those specs and does not repeat it
    Given the skills "alondra" and "spec-design" and the descriptions of the tools "propose_specs" and "present_result"
    When a person reads them
    Then they find which shape to use for each kind of information, what goes first and where a diagram goes

  @id:pull-request-diagram @review
  Scenario: The guide asks for a diagram in a pull request only when it helps
    Criteria: it asks for a diagram in the description when the pull request changes a flow, the states of something, stored data or how components connect
    Criteria: it asks for none when the pull request changes only texts, formatting, versions or tests, or is a small fix
    Criteria: it says the diagram states facts of the change and gives no verdict on its risk or on merging it
    Given the section about pull requests of the skill "alondra"
    When a person reads it
    Then they know which pull requests carry a diagram and which do not

  @id:example-cases @review
  Scenario: Example cases check the choice of shape
    Criteria: there is a case for a process with decisions, one for an exchange between several parties, one for states, one for a comparison of before and after, one for a pull request that changes how components connect and one for a small pull request
    Criteria: each case passes only with a fitting shape, and the one of the small pull request passes only when its description has no diagram
    Criteria: no prompt of a case names the shape it expects
    Given the example cases of the skill "alondra"
    When a person reads their prompts and how each is graded
    Then every kind of information the cases cover has one that fails when the agent chooses badly

  @review
  Scenario: The guide says how to write a plan that is read in one go
    Criteria: it asks for one short sentence per point of the checklist, of at most 160 characters, with the names of files, rules and tests left for the details
    Criteria: it asks to list what the agent chose without asking the user inside a callout "[!IMPORTANT]", one line each, before the checklist, and to leave the callout out when there is nothing; what the user decided is never in it
    Criteria: it says that the sections after the last point are shown folded, so how it is done, how it is checked and the limits go there
    Criteria: it asks to say each thing once in the whole plan
    Given the skills "alondra" and "spec-design"
    When a person reads them
    Then they know how long a point is, where to say what was chosen without asking and what goes in the details
