# Sending again from the iOS and Mac apps

## How the apps send again
<!-- section: app-resend.delivery-overview explains: app-resend.delivery -->

A request is sealed with a deadline. Before sending it again the app checks the time left: with
less than 15 seconds it seals it again, unless it is a change that may already have reached the
Mac, whose outcome is then unknown and is asked for, not repeated. Deadlines count only the time
the app runs. Retries are started by events (the Mac answers, the app returns to the front, a
push, a network change), also when the account server is down. An answer given from a
notification that could not be sent is announced only if it is still waiting after 30 seconds.

An answer that may have reached the Mac is asked for by its id first. When the Mac says it has no
record of it, the app sends the same answer again under the same id, so the Mac does it once. An
answer that reached the Mac and waits there for another action to end is in progress, not missing: the
app keeps it as sent and asks again on the next event. When
the Mac says it was interrupted halfway, expired, or belongs to another answer, it is not repeated.
A connection cut while the answer is being prepared waits for the next event, like any other cut.

## What happens to the text of an answer that was not sent

The text stays where the user can see it:

- The device could not save the answer, or too many still wait: the error says which, and the card
  keeps the text.
- Another card replaced the one answered: the Mac names it in `replaced_by`, and the app brings it to
  the front with the text written in its reply. It is never sent on its own, because the new card may
  ask something else. The text of a card that asks for a secret goes only to another that does.
- The card was withdrawn: a notice stays until the user closes it, and copies the text.

## What the Mac's log says of an answer that failed

The app tells the Mac why with `POST /delivery-failures`, the next time it reaches it, and the Mac
writes one line:

`app delivery failed: client=ios stage=prepare cause=<kind of failure> code=<its code>`

The line never holds the text, the card or the device. The app keeps up to 20 reasons in memory and
loses them when it closes; a Mac with an older Alondra ignores them.
