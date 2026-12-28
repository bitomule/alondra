# Files outside the task

What the validator of a task is told about the files its branch changed. The spec
`task-flow.files-outside-the-task` is the source of truth.

## Files outside the task
<!-- section: delivery-coverage.files-outside-the-task-overview explains: delivery-coverage.files-outside-the-task -->

Once a task's work is handed over for validation, the validator is told which files the branch
changed outside the components of the task, and says in the delivery whether each belongs to the
work. A file is inside when a component of the task owns it, as the spec engine classifies it, or
names it as an input, and the files of the specs are always inside. With a component that owns the
rest of the repository, a file of the rest is inside exactly when that component is one of the
task's.
