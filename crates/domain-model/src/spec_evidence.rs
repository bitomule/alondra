//! The captures a delivery may change without approval: images an approved `@evidence:` pattern
//! matches, the evidence of a judgment rather than a spec.
use crate::specs::{engine, fingerprint, fingerprint_of, line_drift, Files, SpecDirs, SpecFileKind, SpecFiles};
use std::collections::BTreeSet;

const IMAGE_EXTENSIONS: [&str; 3] = [".png", ".jpg", ".jpeg"];

/// Whether `path` is a file an `@evidence:` pattern names, as the spec engine reads it: the pattern
/// matches it from the root of the repository or, for a file inside `component_folder`, from there.
pub fn evidence_matches(pattern: &str, component_folder: &str, path: &str) -> bool {
    engine::matches(pattern, path)
        || path.strip_prefix(component_folder).and_then(|rest| rest.strip_prefix('/')).is_some_and(|rest| engine::matches(pattern, rest))
}

#[derive(Default)]
pub(crate) struct ApprovedEvidence {
    /// Each approved pattern with the folder of the component of its scenario.
    patterns: Vec<(String, String)>,
    cited: BTreeSet<String>,
}

impl ApprovedEvidence {
    /// A pattern counts when `head` holds its feature file as `allowed` or as `base` does; an image
    /// any spec of either side cites as a mockup or a diagram stays a spec.
    pub(crate) fn of(head: &dyn Files, base: &dyn Files, allowed: &SpecFiles, before: &SpecFiles, dirs: &SpecDirs) -> Self {
        let mut evidence = Self::default();
        for (files, declares) in [(head, true), (base, false)] {
            for path in files.paths().into_iter().filter(|path| dirs.kind(path) == Some(SpecFileKind::Spec)) {
                let Some(bytes) = files.read(&path) else { continue };
                let Ok(spec) = engine::read_spec(&path, &bytes) else { continue };
                let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
                let cited = spec.diagrams.iter().chain(&spec.mockups)
                    .chain(spec.scenarios.iter().flat_map(|scenario| scenario.diagrams.iter().chain(&scenario.mockups)));
                evidence.cited.extend(cited.map(|file| format!("{folder}/{file}")));
                if !declares {
                    continue;
                }
                let held_as_approved = allowed.get(&path).is_some_and(|approved| {
                    match before.get(&path).and_then(|earlier| line_drift(&path, head, base, approved.as_ref(), earlier.as_ref())) {
                        Some(drift) => drift.is_none(),
                        None => fingerprint_of(Some(&bytes)) == fingerprint(approved.as_ref()),
                    }
                });
                if held_as_approved || base.read(&path).is_some_and(|held| held == bytes) {
                    evidence.patterns.extend(spec.scenarios.iter()
                        .filter_map(|scenario| scenario.judgment.as_ref()?.pattern.clone())
                        .map(|pattern| (pattern, folder.to_owned())));
                }
            }
        }
        evidence
    }

    pub(crate) fn exempts(&self, path: &str) -> bool {
        IMAGE_EXTENSIONS.iter().any(|extension| path.ends_with(extension))
            && !self.cited.contains(path)
            && self.patterns.iter().any(|(pattern, folder)| evidence_matches(pattern, folder, path))
    }
}
