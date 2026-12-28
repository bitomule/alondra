// implements: spec-proposals
//! What Alondra reads of the files an agent names by their `source` in a task's worktree, once, when
//! the call arrives: a text into `text`, a mockup into the copy Alondra keeps.
use crate::spec_worktrees::SpecWorktrees;
use alondra_domain_model::specs::{self, KeptImages, SpecFile, MAX_MOCKUP_BYTES, MAX_SPEC_FILES, MAX_SPEC_FILE_BYTES};
use alondra_domain_model::DomainError;
use std::path::Path;

/// Reads every `source` of `files` from the worktree at `root`; without `images` the mockups are
/// left as they are. A source Alondra cannot take refuses the whole call. What a sender says of a
/// mockup is never taken as it is. A file with both a text and a source, a change of too many files
/// and a task without a worktree are left for the domain to refuse.
pub fn read_sources(worktree: Option<(&dyn SpecWorktrees, &Path)>, images: Option<&dyn KeptImages>, files: &mut [SpecFile]) -> Result<(), DomainError> {
    let many = files.len() > MAX_SPEC_FILES;
    for (index, file) in files.iter_mut().enumerate() {
        file.mockup = None;
        let mockup = specs::mockup_name(&file.path);
        let Some(source) = file.source.clone() else { continue };
        let Some((port, root)) = worktree else { continue };
        if many || (!mockup && file.text.is_some()) {
            continue;
        }
        let refused = |message: String| {
            let mut refused = DomainError::new("invalid_input", message);
            refused.subject = Some(format!("files[{index}].source"));
            refused
        };
        if mockup {
            let Some(images) = images else { continue };
            let bytes = port.file(root, &source, MAX_MOCKUP_BYTES).map_err(|why| refused(format!("Alondra could not read the mockup: {why}")))?;
            file.mockup = Some(images.keep(&bytes).ok_or_else(|| refused(format!("{source} is not a PNG or JPEG image Alondra can read")))?);
        } else {
            let bytes = port.file(root, &source, MAX_SPEC_FILE_BYTES).map_err(|why| refused(format!("Alondra could not read the file: {why}")))?;
            file.text = Some(String::from_utf8(bytes).map_err(|_| refused(format!("{source} is not UTF-8 text")))?);
            file.source = None;
        }
    }
    Ok(())
}
