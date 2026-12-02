@spec:branch-update.boundary
@decision:component-boundaries
Feature: What bringing a branch up to date may reach
  Bringing a task's branch up to date with its base runs git in the task's own worktree and
  pushes only to that task's branch. It reads which files are derived through the spec engine
  and the base's own .gitattributes, so the same repository gives the same result in a test and
  in the daemon.

  @id:depends-only-on-spec-engine @boundary:dependencies
  Scenario: The only component it depends on is the spec engine
    Given the boundary of "branch-update"
    When the components it depends on are listed
    Then they are exactly "spec-engine"
