@spec:task-flow.boundary
@decision:spec-engine/component-boundaries @bazel
Feature: What the task flow rules may reach
  The task flow is a whole made of parts, each a component with its own rules. What this
  component keeps is what all of them share. Its rules decide on the domain's state alone. They read a worktree
  only through what the spec engine and the domain's ports hand them, so the same
  commands give the same state in a test, in the daemon and on a replay.

  @id:rules-reach-nothing-outside
  Scenario: The rules never reach the disk, the network, a program or a thread
    Given the rule files of "task-flow" and of its parts: [[approved-specs/approved-reference-sections]], [[codex-cut/codex-cut]], [[delivered-prs/own-stack]], [[delivery-coverage/uncovered-files]], [[finished-checks/finished-checks]], [[host-state/host-state]], [[kept-components/kept-components]], [[kept-slot/kept-slot]], [[lost-signal/lost-signal]], [[merged-delivery/merged-delivery]], [[node-contradiction/contradiction]], [[node-stall/stall]], [[pr-records/replaced-pr-record]], [[probata-delivery/probata-delivery]], [[requested-changes/requested-changes]], [[running-reason/declared-wait]], [[spec-decisions/approval-notice]], [[spec-proposals/probata-proposals]], [[specs-without-stages/specs-without-stages]], [[task-cancel/cancel]], [[task-ownership/continuation]], [[task-slot/slot]], [[task-waits/task-wait]], [[validation-rounds/blocked-delivery]], [[validation-verdicts/rejected-test]]
    When they are searched for "std::fs", "std::process", "std::net", "std::thread", "std::env", "SystemTime", "Instant", "now_millis" and "random"
    Then none of them is used
