use super::*;

// spec: spec-cli/changed-files/same-answer-as-the-delivery [unit]
#[test]
fn the_command_ci_runs_and_the_delivery_name_the_same_files() {
    let mut project = Project::new();
    write(&project.root, "tools/old.py", "print('old')\n");
    project.base = commit(&project.root, "A file no spec covers");
    for (path, text) in [("tools/old.py", "print('older')\n"), ("tools/report.py", "print()\n"), ("src/tax.rs", CODE_MARK), ("Cargo.lock", "version = 4\n"), ("state/limits.txt", "30\n")] {
        write(&project.root, path, text);
    }
    commit(&project.root, "Changes with and without a spec");

    let mut out = vec![];
    let command = ["alondra-spec", "validate", "--json", "--base", &project.base].map(std::ffi::OsString::from);
    let code = alondra_spec_cli::standalone_in(command, &project.root, vec![], &mut out).unwrap();
    ledger::store::close(&project.root);
    let report: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let named: Vec<&str> = report["items"].as_array().unwrap().iter().filter(|item| item["kind"] == "file").map(|item| item["subject"].as_str().unwrap()).collect();

    assert_eq!((code, named), (1, vec!["tools/old.py", "tools/report.py"]));
    assert_eq!(project.read().uncovered, ["tools/old.py", "tools/report.py"]);
}
