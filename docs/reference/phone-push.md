# Phone pushes

## Priority and retries of a push
<!-- section: phone-push.priority-and-retry-overview explains: phone-push.low-priority-and-retry -->

The Mac sends each push to the iPhone through the relay. An alert that arrives in silence asks the
relay for low priority, which Apple recommends for anything that needs no immediate action. When
the relay answers that Apple is busy, nothing has left the Mac, so the push goes back to the queue
and is tried again after 30 seconds, 2 minutes and 5 minutes, never past the 10 minutes a push is
worth. A send that got no answer may have reached the phone, so it is not repeated.
