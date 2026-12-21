@spec:spec-summaries.spec-view
@decision:spec-cli/probata-is-the-spec-engine
@decision:spec-cards-speak-plainly
Feature: An author reads the views of a change before summarizing it
  The tool "spec_view" answers what the spec engine's views say about the specs of a task's
  worktree, with the draft files the author passes laid over them and every item marked against
  what the worktree's commit holds. The author writes the summary from those views, at the level of
  a behaviour and its cases, instead of from the raw files. It reads and changes nothing else.

  @id:marked-views @unit
  Scenario: The views of a draft come marked against the worktree
    Given a task whose worktree commit holds the spec "github-reads.polling" with the scenario "quiet-prs"
    When its author calls "spec_view" with a draft of "specs/github-reads/polling.feature" that changes the steps of "quiet-prs" and adds the scenario "new-pr"
    Then the answer has the schema "probata.views/0"
    And the view of "quiet-prs" is marked "changed", with the steps it held before under "was", and the view of "new-pr" is marked "new"
    And every file of the worktree holds the same bytes as before the call

  @id:narrowed @unit
  Scenario: A reference narrows the views to one component
    Given a task whose worktree holds the components "github-reads" and "billing"
    When its author calls "spec_view" with the reference "github-reads"
    Then the answer holds only views of the component "github-reads"

  @id:problems @unit
  Scenario: A draft the engine cannot read comes back as its problems
    Given a draft of "specs/github-reads/polling.feature" whose last line, the 12th, is "Scenari: Quiet"
    When the author calls "spec_view" with it
    Then the answer holds no views and lists the problem with the file "specs/github-reads/polling.feature" and the line where the engine stopped reading the draft, the 13th, the end of the file

  @id:changes-nothing @unit
  Scenario: Calling it changes no state
    Given a task with an open change to approved specs
    When a node of the task calls "spec_view"
    Then the task, its specs, its cards and its worktree are the same after the call

  @id:specs-off @unit
  Scenario: A project without specs is refused
    Given a task in a repository without "alondra.toml"
    When its node calls "spec_view"
    Then the call is refused with the code "specs_off"
