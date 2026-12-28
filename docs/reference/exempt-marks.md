# Exempt files

## An exempt file says nothing
<!-- section: spec-cli.exempt-marks-overview explains: spec-cli.exempt-marks -->

`exempt` in a component's file says that a file needs no spec. Probata then reads no mark in it, for
any component. A file that one component exempts and that says it implements or tests another
component's rule would silently count for nothing: the rule would show as untested, and editing the
file would reopen no check.

So `alondra spec validate` and `run` refuse such a file and end with 2, and `record_validation`
writes no judgment while there is one. Each problem names
the file, the component that exempts it and the rules its marks name. To fix it, take the file out of
`exempt`, or remove the mark when the file does not implement or test that rule.
