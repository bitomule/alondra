//! Reads every workflow and composite action of the repository and refuses the ones that could leak
//! a secret: a trigger that runs with the repository's rights on somebody else's code, a secret
//! outside a protected environment, an action that is not pinned to a commit and a token that can
//! write more than a release job needs.

use saphyr::{LoadableYamlNode, ScalarOwned, YamlOwned};
use std::path::{Path, PathBuf};

const PULL_REQUEST_ENVIRONMENT: &str = "pull-request";
const PULL_REQUEST_SECRET: &str = "BUILDBUDDY_API_KEY";
const PROTECTED_ENVIRONMENTS: [&str; 3] = ["release", "cache-warm", PULL_REQUEST_ENVIRONMENT];
const WRITING_ENVIRONMENT: &str = "release";
const REFUSED_TRIGGERS: [&str; 2] = ["pull_request_target", "workflow_run"];
const DIRECTORIES: [&str; 2] = [".github/workflows", ".github/actions"];

enum Node {
    Map(Vec<(String, Node)>),
    List(Vec<Node>),
    Text(String),
    Empty,
}

impl Node {
    fn get(&self, key: &str) -> Option<&Node> {
        match self {
            Node::Map(entries) => entries.iter().find(|(name, _)| name == key).map(|(_, node)| node),
            _ => None,
        }
    }

    fn text(&self) -> Option<&str> {
        match self {
            Node::Text(text) => Some(text),
            _ => None,
        }
    }
}

fn node(yaml: &YamlOwned) -> Option<Node> {
    Some(match yaml {
        YamlOwned::Mapping(map) => Node::Map(
            map.iter().map(|(key, value)| Some((key_text(key)?, node(value)?))).collect::<Option<_>>()?,
        ),
        YamlOwned::Sequence(items) => Node::List(items.iter().map(node).collect::<Option<_>>()?),
        YamlOwned::Value(ScalarOwned::Null) => Node::Empty,
        YamlOwned::Value(ScalarOwned::Boolean(value)) => Node::Text(value.to_string()),
        YamlOwned::Value(ScalarOwned::Integer(value)) => Node::Text(value.to_string()),
        YamlOwned::Value(ScalarOwned::FloatingPoint(value)) => Node::Text(value.to_string()),
        YamlOwned::Value(ScalarOwned::String(value)) => Node::Text(value.clone()),
        YamlOwned::Representation(value, ..) => Node::Text(value.clone()),
        YamlOwned::Tagged(_, inner) => node(inner)?,
        YamlOwned::Alias(_) | YamlOwned::BadValue => return None,
    })
}

fn key_text(key: &YamlOwned) -> Option<String> {
    match node(key)? {
        Node::Text(text) => Some(text),
        _ => None,
    }
}

fn is_word_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '_' | '-')
}

/// What follows each mention of the `secrets` context in an expression.
fn secret_references(expression: &str) -> impl Iterator<Item = &str> {
    expression.match_indices("secrets").filter_map(|(start, word)| {
        let before = expression[..start].chars().next_back();
        let rest = &expression[start + word.len()..];
        let is_property = before == Some('.');
        let is_context =
            !is_property && !before.is_some_and(is_word_character) && !rest.chars().next().is_some_and(is_word_character);
        is_context.then_some(rest)
    })
}

fn names_secrets(expression: &str) -> bool {
    secret_references(expression).next().is_some()
}

fn names_another_secret(expression: &str) -> bool {
    secret_references(expression).any(|rest| {
        let name = rest.strip_prefix('.').and_then(|rest| rest.split(|character| !is_word_character(character)).next());
        name != Some(PULL_REQUEST_SECRET)
    })
}

fn expression_bodies(text: &str) -> Vec<&str> {
    text.split("${{").skip(1).map(|rest| rest.split("}}").next().unwrap_or(rest)).collect()
}

fn any_expression(key: &str, node: &Node, holds: fn(&str) -> bool) -> bool {
    match node {
        Node::Text(text) if key == "if" => holds(text),
        Node::Text(text) => expression_bodies(text).into_iter().any(holds),
        Node::List(items) => items.iter().any(|item| any_expression(key, item, holds)),
        Node::Map(entries) => entries.iter().any(|(name, value)| any_expression(name, value, holds)),
        Node::Empty => false,
    }
}

fn protected_environment(job: &Node) -> Option<&str> {
    let named = match job.get("environment")? {
        Node::Text(name) => name.as_str(),
        map => map.get("name")?.text()?,
    };
    PROTECTED_ENVIRONMENTS.contains(&named).then_some(named)
}

fn misplaced_secret(job_name: &str, job: &Node) -> Option<String> {
    let inherits = job.get("secrets").and_then(Node::text) == Some("inherit");
    let holds = |expression| inherits || any_expression("", job, expression);
    match protected_environment(job) {
        None if holds(names_secrets) => Some(format!("job {job_name} uses a secret outside a protected environment")),
        Some(PULL_REQUEST_ENVIRONMENT) if holds(names_another_secret) => Some(format!(
            "job {job_name} uses a secret other than {PULL_REQUEST_SECRET} in the {PULL_REQUEST_ENVIRONMENT} environment"
        )),
        _ => None,
    }
}

fn refused_triggers(on: &Node) -> Vec<&str> {
    let named: Vec<&str> = match on {
        Node::Text(name) => vec![name],
        Node::List(items) => items.iter().filter_map(Node::text).collect(),
        Node::Map(entries) => entries.iter().map(|(name, _)| name.as_str()).collect(),
        Node::Empty => Vec::new(),
    };
    REFUSED_TRIGGERS.into_iter().filter(|trigger| named.contains(trigger)).collect()
}

enum Grant {
    WriteAll,
    Writes,
    ReadOnly,
}

fn grant(permissions: &Node) -> Grant {
    match permissions {
        Node::Text(text) if text == "write-all" => Grant::WriteAll,
        Node::Map(entries) if entries.iter().any(|(_, value)| value.text() == Some("write")) => Grant::Writes,
        _ => Grant::ReadOnly,
    }
}

fn token_problems(job_name: &str, job: &Node) -> Option<String> {
    match grant(job.get("permissions")?) {
        Grant::WriteAll => Some(format!("job {job_name} can write everything")),
        Grant::Writes if protected_environment(job) != Some(WRITING_ENVIRONMENT) => {
            Some(format!("job {job_name} can write outside the {WRITING_ENVIRONMENT} environment"))
        }
        Grant::Writes | Grant::ReadOnly => None,
    }
}

fn is_digest(text: &str, length: usize) -> bool {
    text.len() == length && text.chars().all(|character| character.is_ascii_hexdigit())
}

fn is_pinned(uses: &str) -> bool {
    if uses.starts_with("./") {
        return true;
    }
    if let Some(image) = uses.strip_prefix("docker://") {
        return image.rsplit_once("@sha256:").is_some_and(|(_, digest)| is_digest(digest, 64));
    }
    uses.rsplit_once('@').is_some_and(|(_, revision)| is_digest(revision, 40))
}

fn used_actions<'a>(node: &'a Node, found: &mut Vec<&'a str>) {
    match node {
        Node::Map(entries) => {
            for (name, value) in entries {
                match value.text() {
                    Some(uses) if name == "uses" => found.push(uses),
                    _ => used_actions(value, found),
                }
            }
        }
        Node::List(items) => items.iter().for_each(|item| used_actions(item, found)),
        Node::Text(_) | Node::Empty => {}
    }
}

fn unreadable(file: &str) -> Vec<String> {
    vec![format!("{file}: cannot be read as a workflow")]
}

fn workflow_problems(file: &str, root: &Node, jobs: &[(String, Node)]) -> Vec<String> {
    let mut problems = Vec::new();
    if let Some(on) = root.get("on") {
        for trigger in refused_triggers(on) {
            problems.push(format!("{file}: trigger {trigger} is not allowed"));
        }
    }
    let Node::Map(top) = root else { return unreadable(file) };
    if top.iter().any(|(name, value)| name != "jobs" && any_expression(name, value, names_secrets)) {
        problems.push(format!("{file}: a secret is given to every job"));
    }
    match root.get("permissions").map(grant) {
        None => problems.push(format!("{file}: the workflow does not declare its permissions")),
        Some(Grant::WriteAll | Grant::Writes) => problems.push(format!("{file}: every job can write")),
        Some(Grant::ReadOnly) => {}
    }
    for (name, job) in jobs {
        problems.extend(misplaced_secret(name, job).map(|problem| format!("{file}: {problem}")));
        problems.extend(token_problems(name, job).map(|problem| format!("{file}: {problem}")));
    }
    problems
}

fn problems(file: &str, text: &str) -> Vec<String> {
    let Ok(documents) = YamlOwned::load_from_str(text) else { return unreadable(file) };
    let [document] = documents.as_slice() else { return unreadable(file) };
    let Some(root @ Node::Map(_)) = node(document) else { return unreadable(file) };
    let mut problems = match (root.get("jobs"), root.get("runs")) {
        (Some(Node::Map(jobs)), _) if jobs.iter().all(|(_, job)| matches!(job, Node::Map(_))) => {
            workflow_problems(file, &root, jobs)
        }
        (None, Some(Node::Map(_))) => Vec::new(),
        _ => return unreadable(file),
    };
    let mut actions = Vec::new();
    used_actions(&root, &mut actions);
    for uses in actions.into_iter().filter(|uses| !is_pinned(uses)) {
        problems.push(format!("{file}: {uses} is not pinned to a commit"));
    }
    problems
}

fn workspace() -> PathBuf {
    std::env::var("RUNFILES_DIR")
        .or_else(|_| std::env::var("TEST_SRCDIR"))
        .map(|root| PathBuf::from(root).join(std::env::var("TEST_WORKSPACE").unwrap_or_else(|_| "_main".into())))
        .unwrap_or_else(|_| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."))
}

fn yaml_files(directory: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            yaml_files(&path, found);
        } else if matches!(path.extension().and_then(|extension| extension.to_str()), Some("yml" | "yaml")) {
            found.push(path);
        }
    }
}

const READ_ONLY: &str = "permissions:\n  contents: read\n";
const STEPS: &str = "    runs-on: ubuntu-24.04\n    steps:\n      - run: echo hello\n";

fn workflow(on: &str, top_level: &str, jobs: &str) -> String {
    format!("on: {on}\n{top_level}jobs:\n{jobs}")
}

fn read_only_workflow(jobs: &str) -> String {
    workflow("push", READ_ONLY, jobs)
}

fn build_job(extra: &str) -> String {
    format!("  build:\n{extra}{STEPS}")
}

fn secret_step(value: &str) -> String {
    format!("    env:\n      VALUE: \"{value}\"\n")
}

fn assert_problems(text: &str, expected: &[&str]) {
    assert_eq!(problems("bad.yml", text), expected, "for:\n{text}");
}

// spec: ci/workflow-policy/repository-passes [unit]
#[test]
fn the_workflows_of_the_repository_follow_the_policy() {
    let root = workspace();
    let mut files = Vec::new();
    for directory in DIRECTORIES {
        yaml_files(&root.join(directory), &mut files);
    }
    let labelled: Vec<(String, String)> = files
        .iter()
        .map(|path| {
            let label = path.strip_prefix(&root).unwrap_or(path).to_string_lossy().into_owned();
            (label, std::fs::read_to_string(path).unwrap_or_default())
        })
        .collect();
    assert!(
        labelled.iter().any(|(label, _)| label == ".github/workflows/ci.yml"),
        "the policy did not read .github/workflows/ci.yml, only {:?}",
        labelled.iter().map(|(label, _)| label).collect::<Vec<_>>()
    );
    let found: Vec<String> = labelled.iter().flat_map(|(label, text)| problems(label, text)).collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
}

// spec: ci/workflow-policy/privileged-triggers [unit]
#[test]
fn a_trigger_that_runs_with_the_repository_rights_is_refused() {
    for trigger in REFUSED_TRIGGERS {
        let jobs = build_job("");
        let word = workflow(trigger, READ_ONLY, &jobs);
        let list = workflow(&format!("[push, {trigger}]"), READ_ONLY, &jobs);
        let map = format!("on:\n  push:\n  {trigger}:\n    types: [completed]\n{READ_ONLY}jobs:\n{jobs}");
        for text in [word, list, map] {
            assert_problems(&text, &[&format!("bad.yml: trigger {trigger} is not allowed")]);
        }
    }
}

// spec: ci/workflow-policy/secret-outside-environment [unit]
#[test]
fn a_secret_outside_a_protected_environment_is_refused() {
    let refused = "bad.yml: job build uses a secret outside a protected environment";
    let holding = |secret: &str, environment: &str| format!("  build:\n{STEPS}{}{environment}", secret_step(secret));
    let cases = [
        holding("${{ secrets.SIGNING_KEY }}", ""),
        holding("${{ secrets['KEY'] }}", "    environment: staging\n"),
        holding("${{ toJSON(secrets) }}", ""),
        "  build:\n    uses: ./.github/workflows/reusable.yml\n    secrets: inherit\n".to_string(),
        holding("${{ secrets.SIGNING_KEY }}", "    environment: \"${{ inputs.target }}\"\n"),
    ];
    for job in cases {
        assert_problems(&read_only_workflow(&job), &[refused]);
    }
}

// spec: ci/workflow-policy/secret-for-every-job [unit]
#[test]
fn a_secret_given_to_every_job_is_refused() {
    let top_level = format!("{READ_ONLY}env:\n  KEY: \"${{{{ secrets.SIGNING_KEY }}}}\"\n");
    assert_problems(&workflow("push", &top_level, &build_job("")), &["bad.yml: a secret is given to every job"]);
}

// spec: ci/workflow-policy/secret-in-environment [unit]
#[test]
fn a_secret_inside_a_protected_environment_is_accepted() {
    for environment in ["release", "cache-warm"] {
        for declaration in declarations(environment) {
            let job = format!("  build:\n{STEPS}{declaration}{}", secret_step("${{ secrets.SIGNING_KEY }}"));
            assert_problems(&read_only_workflow(&job), &[]);
        }
    }
}

fn declarations(environment: &str) -> [String; 2] {
    [format!("    environment: {environment}\n"), format!("    environment:\n      name: {environment}\n")]
}

// spec: ci/workflow-policy/pull-request-key [unit]
#[test]
fn the_cache_key_is_accepted_in_the_environment_of_pull_requests() {
    for declaration in declarations(PULL_REQUEST_ENVIRONMENT) {
        let job = format!("  build:\n{STEPS}{declaration}{}", secret_step("${{ secrets.BUILDBUDDY_API_KEY }}"));
        assert_problems(&read_only_workflow(&job), &[]);
    }
}

// spec: ci/workflow-policy/pull-request-other-secret [unit]
#[test]
fn any_other_secret_in_the_environment_of_pull_requests_is_refused() {
    let refused = "bad.yml: job build uses a secret other than BUILDBUDDY_API_KEY in the pull-request environment";
    let environment = "    environment: pull-request\n";
    let uses = [
        "${{ secrets.SIGNING_KEY }}",
        "${{ secrets['BUILDBUDDY_API_KEY'] }}",
        "${{ secrets.BUILDBUDDY_API_KEY_WRITE }}",
        "${{ secrets.BUILDBUDDY_API_KEY && secrets.SIGNING_KEY }}",
        "${{ toJSON(secrets) }}",
    ];
    for secret in uses {
        let job = format!("  build:\n{STEPS}{environment}{}", secret_step(secret));
        assert_problems(&read_only_workflow(&job), &[refused]);
    }
    let inherited = format!("  build:\n{environment}    uses: ./.github/workflows/reusable.yml\n    secrets: inherit\n");
    assert_problems(&read_only_workflow(&inherited), &[refused]);
}

const UNPINNED: [&str; 6] = [
    "actions/checkout@v5",
    "actions/checkout@main",
    "actions/checkout@3d3c42e",
    "actions/checkout",
    "example/shared/.github/workflows/build.yml@v1",
    "docker://alpine:3",
];

// spec: ci/workflow-policy/unpinned-action [unit]
#[test]
fn an_action_that_is_not_pinned_is_refused() {
    for action in UNPINNED {
        let expected = [format!("bad.yml: {action} is not pinned to a commit")];
        let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
        let workflow = read_only_workflow(&format!("  build:\n{STEPS}      - uses: {action}\n"));
        assert_problems(&workflow, &expected);
        let composite = format!("runs:\n  using: composite\n  steps:\n    - uses: {action}\n");
        assert_problems(&composite, &expected);
    }
}

// spec: ci/workflow-policy/pinned-action [unit]
#[test]
fn a_pinned_or_local_action_is_accepted() {
    let steps = format!(
        "{STEPS}      - uses: actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1\n      - uses: docker://alpine@sha256:{}\n      - uses: ./.github/actions/local\n",
        "0123456789abcdef".repeat(4)
    );
    assert_problems(&read_only_workflow(&format!("  build:\n{steps}")), &[]);
}

// spec: ci/workflow-policy/token-permissions [unit]
#[test]
fn a_token_that_can_write_too_much_is_refused() {
    let jobs = build_job("");
    let cases: [(String, &str); 7] = [
        (format!("on: push\njobs:\n{jobs}"), "the workflow does not declare its permissions"),
        (workflow("push", "permissions: write-all\n", &jobs), "every job can write"),
        (workflow("push", "permissions:\n  contents: write\n", &jobs), "every job can write"),
        (
            read_only_workflow(&build_job("    environment: release\n    permissions: write-all\n")),
            "job build can write everything",
        ),
        (
            read_only_workflow(&build_job("    permissions:\n      contents: write\n")),
            "job build can write outside the release environment",
        ),
        (
            read_only_workflow(&build_job("    environment: cache-warm\n    permissions:\n      contents: write\n")),
            "job build can write outside the release environment",
        ),
        (
            read_only_workflow(&build_job("    environment: pull-request\n    permissions:\n      contents: write\n")),
            "job build can write outside the release environment",
        ),
    ];
    for (text, problem) in cases {
        assert_problems(&text, &[&format!("bad.yml: {problem}")]);
    }
}

// spec: ci/workflow-policy/release-may-write [unit]
#[test]
fn a_release_job_may_write_what_it_names() {
    let job = build_job("    environment: release\n    permissions:\n      contents: write\n");
    assert_problems(&read_only_workflow(&job), &[]);
}

// spec: ci/workflow-policy/unreadable-workflow [unit]
#[test]
fn a_workflow_that_cannot_be_read_is_refused() {
    let texts = ["on: [push\njobs: {", "- push\n- pull_request\n", "just words", "", "on: push\n", "on: push\njobs: []\n"];
    for text in texts {
        assert_problems(text, &["bad.yml: cannot be read as a workflow"]);
    }
}

// spec: ci/workflow-policy/code-owners [unit]
#[test]
fn the_files_that_control_ci_and_releases_have_one_owner() {
    let text = std::fs::read_to_string(workspace().join(".github/CODEOWNERS")).expect("CODEOWNERS is declared as test data");
    let rules: Vec<Vec<&str>> = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(|line| line.split_whitespace().collect())
        .collect();
    let paths: Vec<&str> = rules.iter().map(|rule| rule[0]).collect();
    assert_eq!(
        paths,
        ["/.github/", "/deploy/", "/tools/ci/", "/.bazelrc", "/.bazeliskrc", "/.bazelversion", "/MODULE.bazel"]
    );
    let owners: std::collections::BTreeSet<&[&str]> = rules.iter().map(|rule| &rule[1..]).collect();
    assert_eq!(owners.len(), 1, "every rule names the same owners: {owners:?}");
    assert_eq!(owners.iter().next().map(|owner| owner.len()), Some(1), "a single owner");
}
