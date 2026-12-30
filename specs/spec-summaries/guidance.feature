@spec:spec-summaries.guidance
@decision:what-the-user-decides-opens-with-a-summary
Feature: Agents are told which shape shows a change best
  The skills of the agents say which block to use for each kind of information, that the conclusion
  goes first, and when a pull request deserves a diagram. Example cases run against a real model
  check that an agent chooses a fitting shape and leaves a small pull request without a diagram.

  @id:which-shape @bazel
  Scenario: The guide gives a shape to each kind of information
    Given the skills "alondra" and "spec-design" and the descriptions of the tools "propose_specs" and "present_result"
    When their text is searched
    Then they pair a process with decisions with a flowchart, who talks to whom and in what order with a sequence diagram, the states something goes through with a state diagram, what changes case by case with a before and after, several options or criteria with a table, and a screen with a capture
    And they ask for the conclusion first, before the block that shows it, in plans, results and specs
    And they ask for a diagram beside the spec when the spec describes a process or states
    And they say a plan that goes with specs opens with the summary of those specs and does not repeat it

  @id:pull-request-diagram @bazel
  Scenario: The guide asks for a diagram in a pull request only when it helps
    Given the section about pull requests of the skill "alondra"
    When its text is searched
    Then it asks for a diagram in the description when the pull request changes a flow, the states of something, stored data or how components connect
    And it asks for none when the pull request changes only texts, formatting, versions or tests, or is a small fix
    And it says the diagram states facts of the change and gives no verdict on its risk or on merging it

  @id:example-cases @bazel
  Scenario: Example cases check the choice of shape
    Given the example cases of the skill "alondra"
    When their prompts and graders are read
    Then there is one case for a process with decisions, one for an exchange between several parties, one for states, one for a comparison of before and after, one for a pull request that changes how components connect and one for a small pull request
    And the grader of each case names the shape it accepts, and the one of the small pull request accepts only a description with 0 diagrams
    And the prompts that name the shape their grader accepts are 0

  @agent
  Scenario: The guide says how to write a plan that is read in one go
    Criteria: it asks for one short sentence per point of the checklist, of at most 160 characters, with the names of files, rules and tests left for the details
    Criteria: it asks to list what the agent chose without asking the user inside a callout "[!IMPORTANT]", one line each, before the checklist, and to leave the callout out when there is nothing; what the user decided is never in it
    Criteria: it says that the sections after the last point are shown folded, so how it is done, how it is checked and the limits go there
    Criteria: it asks to say each thing once in the whole plan
    Given the skills "alondra" and "spec-design"
    When a person reads them
    Then they know how long a point is, where to say what was chosen without asking and what goes in the details
