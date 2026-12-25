@spec:relay.device-registry
Feature: The relay's device registry is durable
  The relay keeps the devices of its accounts in one registry file and counts its writes in a
  generation. The account source keeps the highest generation it was told, so a registry restored
  from a copy, which could let in what had since been removed, is held until the operator accepts
  it. One relay serves a registry, and a write that changed nothing on disk can be retried.

  @id:restored-registry-held @unit
  Scenario: A restored registry lets no account in until the operator accepts it
    Given a relay whose account source answers a "registry_generation" above the registry's own
    When the relay reads the source
    Then a route that checks the account and "/readyz" answer 503, also after a restart
    And "GET /v1/operator/registry" answers that generation as "held_behind"
    And after "POST /v1/operator/registry/accept" answers 204, "/readyz" answers 200

  @id:mac-revocation-reads-the-source @unit
  Scenario: A revocation made by a Mac has the source read again
    Given a Mac with a paired phone
    When the Mac revokes the phone with "DELETE /v1/devices/{device_id}"
    Then the relay asks for a new read of the account source at once

  @id:one-relay-per-registry @unit
  Scenario: A second relay on the same registry stops at start
    Given a relay serving a registry
    When a second relay opens that registry
    Then it is refused with "another relay is using this device registry"
    And once the first one ends, the registry opens

  @id:write-that-replaced-nothing @unit
  Scenario: A write that replaced nothing can be retried
    Given a registry whose staging file cannot be written
    When a Mac or a device is enrolled
    Then the answer is 503 with {"error":"registry_unavailable"} and the registry file is unchanged
    And once the staging file can be written, the same enrolment answers 201 without a restart

  @id:previous-schema-kept @unit
  Scenario: A registry of the previous schema keeps what it held
    Given a registry of schema version 2 with a closed account and removal number 1
    When the relay opens it
    Then the account is still refused and the removal number is 1
    And the file is stored with schema version 3 and a guard an earlier relay does not accept
