@spec:direct-connection.hello @bazel
Feature: A connection to the Mac proves which device it is before it is served
  A phone or a terminal can reach the Mac directly, without the relay. Anybody who finds the
  Mac's address can open such a connection, so the first thing said on it is a hello signed by a
  device paired with this Mac. The Mac serves nothing before that hello, and a connection that
  proves nothing neither stays open nor takes the place of one that does.

  @id:paired-device-is-served
  Scenario: A paired device says hello and is served
    Given a device paired with the Mac
    When it connects and says a hello it signed
    Then the hello is answered "ok"
    And its next request is answered with status 200

  Scenario: The Mac takes requests without waiting to hear that its answer arrived
    Given a paired device that said a hello it signed, and a network that has not confirmed the Mac's answer to it
    When the device sends its first request
    Then the Mac answers the request with status 200 while that confirmation is still missing

  @id:unproven-hello-is-refused
  Scenario: A hello that proves no paired device is refused
    Given a hello from a device not paired here, one signed by another key, and one signed for another connection
    When each is said on a connection of its own
    Then each is answered "unauthorized" and its connection is closed with code 1

  @id:silent-connection-is-closed
  Scenario: A connection that never says hello is closed
    Given a connection that says nothing
    When the 5 seconds the Mac gives it pass
    Then the Mac closes it with code 2

  @id:late-hello-is-not-answered
  Scenario: A hello that comes after its time is not answered
    Given a connection the Mac closed because it said no hello in time
    When a paired device says a well signed hello on it
    Then the hello gets no answer

  @id:silent-connections-leave-room
  Scenario: Connections that say nothing leave room for a paired device
    Given as many connections waiting for their hello as the Mac holds
    When a paired device connects and says hello
    Then it is served
    And the oldest connection still waiting is closed with code 3

  Scenario: The Mac's log says how long each part of a new connection took
    Given a paired device that connects, says hello and sends its first request
    When the Mac answers that request
    Then the log has 1 line with the milliseconds of the handshake, of the hello, from the hello to the first request and of its answer
