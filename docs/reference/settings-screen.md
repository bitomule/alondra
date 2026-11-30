# The Settings screen

The terminal's Settings and the model each role uses.

## What the Settings screen may reach
<!-- section: settings-screen.boundary-overview explains: settings-screen.boundary -->

The screen shows what the Mac's views say about its settings and accounts. It reaches no other
component with specs.

## Your accounts in Settings
<!-- section: settings-screen.accounts-overview explains: settings-screen.accounts -->

Settings reads its general settings and your accounts separately, so one can arrive before the
other. Both parts are on screen from the start: each says it is loading until it arrives. If a read
fails, its part says why and offers Retry. It is read again only when something happens: the daemon
pushes a change, the connection to the Mac comes back, you open Settings again or you choose Retry.
No clock retries it, and only one read of a part is under way at a time. While it is, the message
says Alondra is trying again. Rows already on screen stay. Every account is listed, whether or not
it is signed in.

## A role with no chosen model
<!-- section: settings-screen.default-model-overview explains: settings-screen.default-model -->

If you choose no model for a role, new work uses the model its provider takes by default, and the
row says exactly that. If Alondra has read the provider's models and none is its default, the row
asks you to choose one, because new work for that role could not start on it.
