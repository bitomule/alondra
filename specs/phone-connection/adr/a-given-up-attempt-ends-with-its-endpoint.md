+++
title = "An attempt the phone gives up on ends by closing its endpoint"
component = "phone-connection"
+++

## Context

The iroh library the apps use (IrohLib 1.1) cannot cancel a connection attempt: the call goes on
until it connects or times out after 30 seconds. The app stopped waiting for it and started another
on the same endpoint, so attempts piled up. Measured with the real library behind a network that
loses packets, the third attempt connected and the two abandoned ones completed their own
connection to the Mac 0.2 and 1.4 seconds later.

## Decision

An attempt the phone gives up on, or replaces, ends by closing the endpoint it runs on. The next
one opens a fresh endpoint with the same key, so the Mac and the relay see the same device. The
phone also opens a fresh endpoint when it comes back from the background, because the sockets and
the relay connection of the old one may have died while the app slept.

## Consequences

Each retry binds its sockets and reaches the relay again. On this measurement a fresh endpoint took
1 to 80 milliseconds, against the seconds an attempt on a dead one takes to give up. IrohLib 2.0
can be told that the network changed; moving to it is separate work.

## Confirmation

The scenarios of `phone-connection.connect`, one of them against the real library.
