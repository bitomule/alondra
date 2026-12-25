# The relay

How the relay keeps the devices of the accounts it serves.

## The device registry
<!-- section: relay.device-registry-overview explains: relay.device-registry -->

The relay keeps the devices of its accounts in one registry file and counts its writes in a
generation. The account source keeps the highest generation it was told, so a registry restored
from a copy is noticed and held until the operator accepts it. One relay serves a registry, and a
write that changed nothing on disk can be retried.

## What one account may ask of the relay
<!-- section: relay.account-limits-overview explains: relay.account-limits -->

Every account shares the relay, so each one has limits: how many Macs, paired devices and ids it
holds, how many phones it keeps without a pairing, and how often it may change stored state or
send a push to Apple. Past a limit only what is new is refused. An account keeps what it has and
can always remove a device or a Mac it holds. Writing state to disk does not stop the relay from
answering other requests.

## Room for signed requests
<!-- section: relay.request-capacity-overview explains: relay.request-capacity -->

The relay is the server between the phone and the Mac. It remembers each signed request it accepted
for as long as that request could be sent again, and refuses a second copy. Each account has room for
4096 of them, shared by its devices, so an account that fills its room leaves the others theirs. The
time and the signature of a request are checked before the record that all accounts share is touched,
so a forged request never holds it. A time far outside any real clock is refused as a clock out of
step, like any other time too far from the relay's.

## Changing devices
<!-- section: relay.device-gate-overview explains: relay.device-gate -->

Adding or removing a Mac or an iPhone happens one change at a time, and other requests wait for it.
Only a request that proved who it comes from can make them wait; anything else is refused at once.
A request that waited is checked again, so a Mac removed in the meantime changes nothing. After a
removal the relay tells Apple to update the Live Activities of the affected iPhones without keeping
the other requests waiting for Apple's answer.
