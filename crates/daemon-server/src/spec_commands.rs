// implements: task-specs-screen
//! The commands of the spec map, from the sheet library to what the clients are told.
use alondra_domain_model::specs::handle;
use alondra_spec_sheet::commands::{self, Open};
pub use alondra_spec_sheet::commands::{Changes, Refused, Texts};
use alondra_view_model::spec_editor::SpecOpen;

#[derive(Debug, PartialEq, Eq)]
pub struct Done {
    pub changes: Changes,
    pub open: SpecOpen,
}

/// The handle a command is on: the one its action names, or that of the selected `element` for a
/// command a large map holds once.
pub fn target_of(target: &str, element: &str) -> String {
    if target == alondra_view_model::SHORTENED_TARGET { handle(element) } else { target.to_owned() }
}

pub fn run(specs_dir: &str, texts: &Texts, op: &str, target: &str, option: &str, title: &str) -> Result<Done, Refused> {
    let done = commands::run(specs_dir, texts, op, target, option, title, handle)?;
    let open = match done.open {
        Open::Editor { path, line } => SpecOpen::Editor { path, line },
        Open::Preview { node } => SpecOpen::Preview { node },
    };
    Ok(Done { changes: done.changes, open })
}
