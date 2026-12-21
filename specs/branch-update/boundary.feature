@spec:branch-update.boundary
@decision:component-boundaries
Feature: What bringing a branch up to date may reach
  Bringing a task's branch up to date with its base runs git in the task's own worktree and
  pushes only to that task's branch. It reads which files are derived through the spec engine
  and the base's own .gitattributes, the task's specs and what they list through the spec
  reading and the task flow, the specs of a commit through the task close, and the pull
  request through the GitHub reads, so the same repository gives the same result in a test
  and in the daemon.

  @id:depends-only-on-spec-engine @boundary:dependencies
  Scenario: The components it depends on are the ones its code reaches
    Given the boundary of "branch-update"
    When the components it depends on are listed
    Then they are exactly "github-reads", "spec-engine", "spec-reading", "task-close" and "task-flow"
