//! A card shows an image from its attachments, or from the copy Alondra keeps of one. A path of
//! the Mac opens nothing on a phone and an external URL is not the card's to serve, so its words
//! cite neither.
use alondra_core::markdown::images::{EXTENSIONS, images, stored_image};

const LOCAL: [&str; 7] = ["/Users/", "/home/", "/private/", "/var/folders/", "/tmp/", "/Volumes/", "~/"];

/// The first image `markdown` cites that is not a copy Alondra serves: shown as an image, or its
/// path or URL written outside a code block.
pub fn cited_image(markdown: &str) -> Option<String> {
    let shown = images(markdown).into_iter().map(|image| image.url).find(|url| stored_image(url).is_none());
    shown.or_else(|| written_image(markdown))
}

fn written_image(markdown: &str) -> Option<String> {
    let mut fence: Option<&str> = None;
    for line in markdown.lines() {
        let trimmed = line.trim_start();
        if let Some(open) = fence {
            if trimmed.starts_with(open) {
                fence = None;
            }
            continue;
        }
        if let Some(marker) = ["```", "~~~"].into_iter().find(|marker| trimmed.starts_with(marker)) {
            fence = Some(marker);
            continue;
        }
        let words = line.split(|c: char| c.is_whitespace() || "()<>[]{}\"'`|,;«»“”".contains(c));
        if let Some(word) = words.map(|word| word.trim_end_matches(['.', ':', '!', '*', '_'])).map(|word| word.trim_start_matches(['*', '_'])).find(|word| names_an_image(word)) {
            return Some(word.to_owned());
        }
    }
    None
}

fn names_an_image(word: &str) -> bool {
    let external = word.starts_with("http://") || word.starts_with("https://");
    let local = word.starts_with("file://") || LOCAL.iter().any(|root| word.starts_with(root));
    if !external && !local {
        return false;
    }
    let path = word.split(['?', '#']).next().unwrap_or(word);
    path.rsplit('/').next().and_then(|name| name.rsplit_once('.'))
        .is_some_and(|(_, extension)| EXTENSIONS.iter().any(|known| extension.eq_ignore_ascii_case(known)))
}
