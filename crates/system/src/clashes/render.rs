// implements: clash-notice/notice
//! The words an agent reads of a clash, never more than fits.
use super::peers::Tree;
use super::snapshot::Snapshot;

const LIMIT: usize = 2048;
const TITLE: usize = 80;
const HEAD: &str = "Alondra: another task changed the same lines as you. Joining both as they are now would conflict in these files.";
const FOOT: &str = "\nThe other worktree and branch are only to read, never to write. Take this into account and go on: nothing else is asked of you.";

pub(super) struct Other {
    pub task: String,
    header: String,
}

impl Other {
    pub(super) fn of(title: &str, tree: &Tree, found: &Snapshot) -> Self {
        let mut title: String = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.chars().count() > TITLE {
            title = title.chars().take(TITLE - 1).chain(['…']).collect();
        }
        let branch = found.branch.as_deref().map_or_else(|| "no branch".to_owned(), |branch| format!("branch {branch}"));
        let place = match tree {
            Tree::Live(root) => format!("{branch}, worktree {}, its changes since {}", root.display(), short(&found.fork)),
            Tree::Released { .. } => format!("{branch} at commit {}, no worktree: read it with git show", short(&found.head)),
        };
        Self { task: String::new(), header: format!("\n\"{title}\" ({place}):") }
    }
}

fn short(commit: &str) -> &str {
    commit.get(..12).unwrap_or(commit)
}

fn left_out(files: usize) -> String {
    format!("\n- … and {files} more files")
}

/// Every task is named; the files are shared out among them one at a time, each whole.
pub(super) fn notice(tasks: &[(&Other, Vec<&str>)]) -> String {
    let fixed = HEAD.len() + FOOT.len();
    let mut used = fixed;
    let mut named = 0;
    for (other, files) in tasks {
        let needed = other.header.len() + left_out(files.len()).len();
        if used + needed > LIMIT - left_out(tasks.len()).len() {
            break;
        }
        used += needed;
        named += 1;
    }
    let mut listed = vec![0; named];
    let mut full = vec![false; named];
    while full.iter().any(|full| !full) {
        for (index, (_, files)) in tasks.iter().take(named).enumerate() {
            let next = files.get(listed[index]).filter(|file| !full[index] && used + file.len() + 3 <= LIMIT - left_out(tasks.len()).len());
            match next {
                Some(file) => {
                    used += file.len() + 3;
                    listed[index] += 1;
                }
                None => full[index] = true,
            }
        }
    }
    let mut text = HEAD.to_owned();
    for (index, (other, files)) in tasks.iter().take(named).enumerate() {
        text.push_str(&other.header);
        for file in &files[..listed[index]] {
            text.push_str("\n- ");
            text.push_str(file);
        }
        if files.len() > listed[index] {
            text.push_str(&left_out(files.len() - listed[index]));
        }
    }
    if tasks.len() > named {
        text.push_str(&format!("\nand {} more tasks", tasks.len() - named));
    }
    text.push_str(FOOT);
    text
}
