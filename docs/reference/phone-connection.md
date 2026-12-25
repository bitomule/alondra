# The phone's connection

## How the phone reaches the Mac
<!-- section: phone-connection.connect-overview explains: phone-connection.connect, decision:a-given-up-attempt-ends-with-its-endpoint -->

The phone opens one iroh connection to each paired Mac when the app comes to the front. An attempt
that does not answer within a few seconds is given up, its network endpoint is closed and the next
attempt opens a fresh one, so the Mac never sees two at once. A network change does the same.

## What is shown while it connects
<!-- section: phone-connection.saved-data-overview explains: phone-connection.saved-data -->

The last cards and tasks stay on screen, muted, under a line that says when the Mac last confirmed
them. Once connected the phone asks the Mac at once what changed, and the mark goes when the queue
on screen is the Mac's. Answering a saved card is allowed: the Mac refuses it if it no longer waits.
