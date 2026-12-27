// implements: delivery-captures
//! What a pull request's description shows of a final delivery's captures, and what the delivery
//! must attach for it: an uploaded image names its file in its alt text, a file of the repository
//! is refused unless a spec keeps it as evidence, and any other image is not a capture.
use alondra_core::markdown::images::{self, IMAGE_MAX_BYTES};

pub const MOST_CAPTURES: usize = 100;

/// A file the final delivery attaches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachedFile {
    pub name: String,
    pub bytes: u64,
    pub content: Content,
}

/// What the file of an attachment turned out to be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Content {
    Image,
    NotAnImage,
    Missing,
    OutOfReach,
    Forbidden,
}

/// A pull request's description and where it lives.
#[derive(Clone, Copy, Debug)]
pub struct Description<'a> {
    pub host: &'a str,
    pub repository: &'a str,
    pub body: &'a str,
}

/// The captures of the delivery in the order its card shows them, and every problem found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    pub captures: Vec<String>,
    pub problems: Vec<String>,
}

enum Shown {
    Upload,
    RepositoryFile(String),
    Other,
}

pub fn read(description: Description<'_>, attached: &[AttachedFile], evidence: &[String]) -> Reading {
    let mut reading = Reading::default();
    let mut uploads = false;
    for (index, image) in images::images(description.body).iter().enumerate() {
        match classify(description, &image.url) {
            Shown::Other => {}
            Shown::RepositoryFile(path) if kept_as_evidence(&path, evidence) => {}
            Shown::RepositoryFile(path) => reading.problems.push(format!(
                "Captures do not go in the repository: {path} is a file of the repository. Upload it as an attachment of the pull request, attach it to the final result and remove it from the commit."
            )),
            Shown::Upload => {
                uploads = true;
                let name = image.alt.trim();
                if name.is_empty() {
                    reading.problems.push(format!("Image {} of the pull request has no file name: write the file's name as its alt text.", index + 1));
                } else if !attached.iter().any(|file| file.name == name) {
                    reading.problems.push(format!("The pull request shows {name} but the delivery does not attach it: attach the same file to the final result."));
                } else if !reading.captures.iter().any(|known| known == name) {
                    reading.captures.push(name.to_owned());
                }
            }
        }
    }
    if !uploads {
        reading.captures = attached.iter().filter(|file| file.content == Content::Image).map(|file| file.name.clone()).collect();
    }
    for name in &reading.captures {
        let Some(file) = attached.iter().find(|file| &file.name == name) else { continue };
        let problem = match file.content {
            Content::Image if file.bytes > IMAGE_MAX_BYTES => "is larger than 10 MB: upload and attach a smaller file.",
            Content::Image => continue,
            Content::NotAnImage => "is not a PNG or JPEG image: upload and attach it as one of those.",
            Content::Missing => "cannot be read: the attached file no longer exists. Attach a file that exists.",
            Content::OutOfReach => "cannot be read: the attached file is outside Alondra's files folder and the task's worktrees. Copy it into your worktree and attach that copy.",
            Content::Forbidden => "cannot be read: Alondra has no permission to open the attached file. Give it read permission and deliver again.",
        };
        reading.problems.push(format!("{name} {problem}"));
    }
    if reading.captures.len() > MOST_CAPTURES {
        reading.problems.push(format!("The delivery has {} captures; at most {MOST_CAPTURES}: remove some from the pull request and from the final result.", reading.captures.len()));
    }
    reading
}

/// The patterns of committed evidence a feature file Probata reads names, one per `Evidence:` line.
pub fn evidence_patterns(feature: &str) -> Vec<String> {
    let mut quoted = false;
    feature
        .lines()
        .map(str::trim)
        .filter(|line| {
            quoted ^= line.starts_with("\"\"\"");
            !quoted
        })
        .filter_map(|line| line.strip_prefix("Evidence:"))
        .map(|pattern| pattern.trim().to_owned())
        .filter(|pattern| !pattern.is_empty())
        .collect()
}

fn kept_as_evidence(path: &str, evidence: &[String]) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    (0..segments.len()).any(|from| {
        let tail = segments[from..].join("/");
        evidence.iter().any(|pattern| alondra_spec_engine::matches(pattern, &tail))
    })
}

fn classify(description: Description<'_>, url: &str) -> Shown {
    if !url.is_empty() && !url.contains(':') && !url.starts_with(['/', '#', '~', '?']) && !url.chars().any(char::is_control) {
        let path = url.split(['?', '#']).next().unwrap_or_default().trim_start_matches("./");
        return if path.is_empty() { Shown::Other } else { Shown::RepositoryFile(path.to_owned()) };
    }
    let Some((host, path)) = url.strip_prefix("https://").and_then(|rest| rest.split_once('/')) else { return Shown::Other };
    let host = host.to_ascii_lowercase();
    let path = path.split(['?', '#']).next().unwrap_or_default();
    let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
    let provider = crate::normalize_pr_host(description.host);
    let own = |owner: &str, repo: &str| format!("{owner}/{repo}").eq_ignore_ascii_case(description.repository);
    if host == "private-user-images.githubusercontent.com" {
        return Shown::Upload;
    }
    if host == "raw.githubusercontent.com" && provider == "github.com" {
        return match parts.as_slice() {
            [owner, repo, _reference, rest @ ..] if own(owner, repo) && !rest.is_empty() => Shown::RepositoryFile(rest.join("/")),
            _ => Shown::Other,
        };
    }
    if host != provider {
        return Shown::Other;
    }
    match parts.as_slice() {
        ["user-attachments", "assets", _] | [_, _, "assets", _, _] => Shown::Upload,
        [owner, repo, "blob" | "raw", _reference, rest @ ..] if own(owner, repo) && !rest.is_empty() => Shown::RepositoryFile(rest.join("/")),
        _ => Shown::Other,
    }
}
