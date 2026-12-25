@spec:rollback.previous-version
Feature: Going back to the previous installed version
  `alondra rollback` returns the client and the service to the previous installed release in one
  step, from the signed archives of earlier releases kept on this Mac. It needs no daemon, no
  task and no network, and it changes nothing until the archive and its signatures are verified.

  @id:previous-version-is-chosen @unit
  Scenario: The highest cached version below the installed one is installed
    Given version 0.3.95 is installed
    And the release cache holds prepared 0.3.93, 0.3.94, 0.3.95 and 0.3.96
    When the user runs "alondra rollback"
    Then the install links point to 0.3.94
    And the output says "Installed alondra 0.3.94"

  @id:explicit-version @unit
  Scenario: A chosen version is installed
    Given version 0.3.95 is installed
    And the release cache holds prepared 0.3.93 and 0.3.94
    When the user runs "alondra rollback --to 0.3.93"
    Then the install links point to 0.3.93

  @id:no-older-version @unit
  Scenario: Nothing older is cached
    Given version 0.3.93 is installed
    And the release cache holds prepared 0.3.93 only
    When the user runs "alondra rollback"
    Then the command fails with "No older version is cached"
    And the install links still point to 0.3.93

  @id:tampered-archive-refused @unit
  Scenario: An archive that differs from its manifest is refused
    Given version 0.3.95 is installed
    And the cached archive of 0.3.94 has other bytes than its manifest says
    When the user runs "alondra rollback"
    Then the command fails naming the checksum mismatch
    And the install links still point to 0.3.95
    And no keg of 0.3.94 exists

  @id:signature-verified @unit
  Scenario Outline: A binary without the release signature is refused
    Given version 0.3.95 is installed
    And the cached 0.3.94 holds a binary <problem>
    When the user runs "alondra rollback"
    Then the command fails naming that binary
    And the install links still point to 0.3.95

    Examples:
      | problem                           |
      | whose signature does not verify   |
      | signed by another team            |

  @id:preflight-refusal-keeps-install @unit
  Scenario: A version that refuses this HOME is not installed
    Given version 0.3.95 is installed
    And the cached 0.3.94 daemon refuses to start on this HOME
    When the user runs "alondra rollback"
    Then the command fails with the daemon's reason
    And the install links still point to 0.3.95

  @id:service-restarted-under-launchd @unit
  Scenario: The service is restarted by its own repair
    Given version 0.3.95 is installed
    When the user runs "alondra rollback"
    Then the service repair of the 0.3.94 client runs once, after the links changed
    And no process is started outside launchd

  @id:both-versions-checked @unit
  Scenario: The client and the service must both report the previous version
    Given version 0.3.95 is installed
    When the user runs "alondra rollback" and the service then reports 0.3.94
    Then the output says "alondra 0.3.94 runs as client and service"
    And the exit code is 0

  @id:failed-service-restores @unit
  Scenario: A service that never reports the version restores the install
    Given version 0.3.95 is installed
    When the user runs "alondra rollback" and the service never reports 0.3.94
    Then the install links point to 0.3.95 again
    And the service repair runs a second time
    And the command fails saying the service did not reach 0.3.94

  @id:updates-held @unit
  Scenario: Updates stay held until the user releases them
    Given version 0.3.95 is installed
    When the user runs "alondra rollback"
    Then Homebrew's pin of alondra exists

  @id:updates-held-2 @unit
  Scenario: Updates stay held until the user releases them (2)
    Given version 0.3.95 is installed
    And the user runs "alondra rollback"
    And Homebrew's pin of alondra exists
    When the user runs "alondra rollback --release"
    Then Homebrew's pin of alondra does not exist
    And the install links are unchanged

  @id:no-daemon-no-network @unit
  Scenario: Nothing needs the daemon, a task or the network
    Given the daemon is stopped and the network is unreachable
    And version 0.3.95 is installed
    When the user runs "alondra rollback"
    Then the install links point to 0.3.94
