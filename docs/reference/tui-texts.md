# Texts of the TUI

Words the TUI writes itself, outside the screens the daemon builds. The specs under
`specs/new-request-composer/` and `specs/tui-commands/` are the source of truth; where this page
disagrees with one, the spec wins.

## What the composer may reach
<!-- section: new-request-composer.boundary-overview explains: new-request-composer.boundary -->

The composer draws the fields of the daemon's form and depends on no other component with specs.

## The composer in the user's language
<!-- section: new-request-composer.labels-overview explains: new-request-composer.labels -->

The field for pull requests reads «PRs» with «Revisar cada una» or «Merge automático», the same
words as on the iPhone and the Mac. An empty field agrees with its name: «Proyecto: ninguno»,
«Incidencia: ninguna».

## What the command line may reach
<!-- section: tui-commands.boundary-overview explains: tui-commands.boundary -->

The command line turns what is typed after «:» into a screen and depends on no other component
with specs.

## Commands in both languages
<!-- section: tui-commands.names-overview explains: tui-commands.names -->

Every screen has a Spanish and an English command, «:bandeja» and «:inbox», «:tareas» and
«:tasks», and both work in either language. The help lists only the commands of the user's
language.
