+++
title = "The phone keeps its last screens on disk"
component = "phone-connection"
+++

## Context

The phone kept its screens only in memory, so opening the app from nothing waited for the account
server, the relay and the Mac before it showed anything. In 75 openings seen from the Mac, the first
screen was answered 0.9 seconds after the first request in the middle case and 3 seconds or more in
one of ten, without counting the time to connect.

## Decision

The phone saves Waiting for You, Tasks and the 50 cards and tasks opened last, without their
attachments, until newer ones replace them. They are shown at once and marked as saved. The app
opens before it checks the account, and checks it behind.

## Consequences

The text of cards stays on the phone, protected by iOS and out of its backups, until the user signs
out, forgets the Mac or the Mac stops accepting the phone. With an expired session, what was saved is
seen until the check ends. The Mac still decides on every request whether the phone is accepted.

## Confirmation

The scenarios of `phone-connection.launch`.
