// implements: ci/linux-tests
//! `unpassed-tests <root> <bazel query>`: the tests of the query with no pass at their present
//! fingerprint, one per line. It ends with 0 when there is none, 1 when it lists some and 2 when it
//! cannot tell, as `probata validate --list --targets` does.

use std::path::Path;
use std::process::ExitCode;

fn unpassed(root: &Path, select: &str) -> Result<Vec<String>, String> {
    let workspace = probata::read(&probata::Source::Folder, &[root.join("specs")], root)?;
    if let Some(found) = workspace.errors().next() {
        return Err(format!("{}: {}", found.file, found.message));
    }
    let targets = workspace.unpassed_targets(root, Some("bazel"), select)?;
    Ok(targets.into_iter().map(|target| target.id).collect())
}

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let (Some(root), Some(select), None) = (arguments.next(), arguments.next(), arguments.next()) else {
        eprintln!("usage: unpassed-tests <root> <bazel query>");
        return ExitCode::from(2);
    };
    match unpassed(Path::new(&root), &select) {
        Ok(targets) => {
            targets.iter().for_each(|target| println!("{target}"));
            ExitCode::from(u8::from(!targets.is_empty()))
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::from(2)
        }
    }
}
