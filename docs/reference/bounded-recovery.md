# Bounded recovery

## Why a recovery always ends
<!-- section: session-recovery.bounded-recovery-overview explains: session-recovery.bounded-recovery, decision:recovery-never-repeats-without-end -->

Alondra stops a host that was handed an input and wrote nothing for 300 seconds. A message it keeps back because a blocking question of the task waits for the user was never handed, so it starts no such wait: the host stays, and the same session reads the message together with the answer. The question counts whichever session of the task asked it, and a later session that rests on it is not told to go on.

A session that cannot go on is replaced by a new one, and those replacements are counted across sessions. The turn a new session starts with does not set the count back, because a session that can never be resumed runs that turn too; the result of a later turn does. After 2 new sessions in a row the next loss puts the task in "No arranca · Alondra lo revisa", with a case for the orchestrator and no card for the user. The events that let such a task try again allow one more new session.

When Alondra takes over a live host that says its native process was lost, or whose process is gone while its endpoint still answers, it ends that host once and takes the task over from there. If it finds the host lost again, that takeover failed: it is counted, and after 6 failures in a row the task cannot start. The log of Alondra holds each attempt with its number and cause.
