# Sending again from the iOS and Mac apps

## How the apps send again
<!-- section: app-resend.delivery-overview explains: app-resend.delivery -->

A request is sealed with a deadline. Before sending it again the app checks the time left: with
less than 15 seconds it seals it again, unless it is a change that may already have reached the
Mac, whose outcome is then unknown and is asked for, not repeated. Deadlines count only the time
the app runs. Retries are started by events (the Mac answers, the app returns to the front, a
push, a network change), also when the account server is down. An answer given from a
notification that could not be sent is announced only if it is still waiting after 30 seconds.
