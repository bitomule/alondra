# How scheduled work merges

Who decides whether the pull requests of a schedule or a request wait for the user's review. The
spec `specs/task-flow/schedule-merge.feature` is the source of truth; where this page disagrees with
it, the spec wins.

## The user's setting decides
<!-- section: merged-delivery.schedule-merge-overview explains: merged-delivery.schedule-merge -->

The user sets how pull requests merge, in general and for each project: after their review, or
automatically once the checks pass. A schedule the orchestrator creates or edits follows the setting
of its project, like one the user creates without a choice of its own. The schedule stores no merge
choice, so each run reads the setting as it is then.

The orchestrator cannot name a merge choice for a schedule, not even the one the setting already
has: the draft is refused, nothing is saved and the refusal says to leave the option out. Its tool
does not offer the option. An edit replaces the whole schedule, so a schedule the orchestrator edits
follows the setting whatever it had before.

A request the orchestrator creates cannot ask for automatic merge either: only the user's own
requests can.
