# The screens of a task's specs

Where the user reads and edits the specs of a task. The specs under `specs/task-specs-screen/`
are the source of truth; where this page disagrees with one, the spec wins.

## Opening a task's specs from its detail
<!-- section: task-specs-screen.from-task-detail-overview explains: task-specs-screen.from-task-detail -->

The detail of a task with specs always has one button to them, in the terminal, the iPhone app
and the Mac app. While the task's plan waits for approval the button is "Edit the specs" and opens
the editor of the proposed specs. Once the plan is approved it is "See the specs" and opens the
same screen read only: each approved spec drawn as its explanation and its scenarios, marked new
or changed against what the project had, never as raw Gherkin. In the terminal both use the key e,
so the same key always opens a task's specs.

The screen is drawn from the specs Alondra stored with the task, never from the worktree, so a
completed or cancelled task still shows what it promised after its worktree is gone. A task with
no proposed or approved specs has no button.

When the implementer asked to change the approved specs and that change waits for the user, the
screen opens with a notice that links to the change's card. The change is decided there; the
screen keeps showing what is approved until it is.

This screen does not show the whole specs of the components a task touches, only what the task
proposed or had approved.
