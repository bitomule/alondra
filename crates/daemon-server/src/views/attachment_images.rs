use std::collections::HashMap;
use std::io::Read;
use std::path::Path;
use std::sync::{Mutex, OnceLock};

use alondra_domain_model::DomainState;

const HEADER_BYTES: usize = 512;

static KNOWN: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();

/// The digests of the attachments whose stored copy is an image by how it starts, whatever its name
/// says. A copy is addressed by its digest and never changes, so each is read once; one that cannot
/// be read is asked again next time.
pub(super) fn image_digests(home: &Path, state: &DomainState) -> Vec<String> {
    let mut known = KNOWN.get_or_init(Default::default).lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut digests = std::collections::BTreeSet::new();
    for attachment in state.interactions.values().flat_map(|interaction| &interaction.attachments) {
        let digest = &attachment.content_digest;
        let is_image = match known.get(digest) {
            Some(known) => *known,
            None => match header(&home.join(&attachment.content_reference)) {
                Some(header) => {
                    let is_image = alondra_core::markdown::images::image_extension(&header).is_some();
                    known.insert(digest.clone(), is_image);
                    is_image
                }
                None => false,
            },
        };
        if is_image {
            digests.insert(digest.clone());
        }
    }
    digests.into_iter().collect()
}

fn header(path: &Path) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(HEADER_BYTES);
    std::fs::File::open(path).ok()?.take(HEADER_BYTES as u64).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
#[path = "attachment_images_tests.rs"]
mod tests;
