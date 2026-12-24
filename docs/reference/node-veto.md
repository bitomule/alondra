# The node veto

What Alondra refuses to the sessions it runs, whatever their permission mode says.

## What a node may never run
<!-- section: node-veto.refusals-overview explains: node-veto.refusals, decision:the-node-veto-runs-in-the-host -->

A task's agent, its subagents and the orchestrator run as the user on the Mac, and the auto mode
approves most of their tool calls without asking. Five kinds of call are refused anyway, each with
a text that says what to do instead. The CLI commands `alondra answer`, `send`, `device` and
`orchestrator` act as the user, so a node uses its Alondra tools instead. `sqlite3` on Alondra's
databases must be read-only, because writing to them skips the rules the daemon keeps its tasks and
cards consistent with. The user's signing key is out of reach of every tool. Other apps' data in
`~/Library/Containers` and `~/Library/Group Containers`, and walks of the whole disk or home folder,
are refused because macOS then asks the user, again and again, to let Alondra read them. A command
run with Monitor is checked like a Bash command.

The rules live only in the hosts, tested against one list of cases with the exact text each refusal
gives. A host started by a release older than the veto of its harness (0.3.90 for Claude, 0.3.91 for
Codex, 0.3.105 for Antigravity) does not have them, so after an update the daemon replaces it with a
new host that resumes the same session.

## How the Claude host refuses
<!-- section: node-veto.hook-overview explains: node-veto.hook -->

The Claude host checks every tool call before it runs, in its own process, for a task's agent, its
subagents and the orchestrator. A refused call never runs and never becomes a card; the session
reads the refusal and goes on. Calls the auto mode approves are checked too, which is why the check
happens before the permission mode decides. If the check fails, the call goes on to the normal
permission flow. Claude sessions also start without CronCreate and ScheduleWakeup: Alondra cannot
see a wake a session schedules for itself, so the tools are not offered at all.
