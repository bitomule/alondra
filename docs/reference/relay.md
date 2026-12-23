# The relay

What the relay, the service that connects phones to Macs away from home, promises.

## Changing devices
<!-- section: relay.device-gate-overview explains: relay.device-gate -->

Adding or removing a Mac or an iPhone happens one change at a time, and other requests wait for it.
Only a request that proved who it comes from can make them wait; anything else is refused at once.
A request that waited is checked again, so a Mac removed in the meantime changes nothing. After a
removal the relay tells Apple to update the Live Activities of the affected iPhones without keeping
the other requests waiting for Apple's answer.
