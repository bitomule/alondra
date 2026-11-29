//! The owner of a node decides by what a provider's adapter declares, never by which provider it
//! is: no branch on a provider's name, its native driver or its native modules.
pub(crate) const PROVIDER_DECISIONS: [&str; 11] = [
    "Provider::Claude", "Provider::Codex", "Provider::Antigravity",
    "\"claude", "\"codex", "\"antigravity",
    "claude_", "codex_", "antigravity_",
    "from_driver", ".driver() ==",
];

/// The lines of `source` that decide by a provider's name: outside comments, and outside the
/// one-line items compiled only for tests (`#[cfg(test)]` and the attributes after it, then the
/// `mod` or `use` they apply to).
pub(crate) fn provider_decisions(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut test_item = false;
    for (at, line) in source.lines().enumerate() {
        let code = line.trim();
        if code == "#[cfg(test)]" {
            test_item = true;
            continue;
        }
        if test_item {
            test_item = code.starts_with("#[");
            if test_item || code.ends_with(';') {
                continue;
            }
        }
        if !code.starts_with("//") && PROVIDER_DECISIONS.iter().any(|name| code.contains(name)) {
            found.push(format!("{}: {code}", at + 1));
        }
    }
    found
}

#[test]
fn the_node_owner_decides_by_capabilities_never_by_a_providers_name() {
    let found = provider_decisions(include_str!("../sdk_owner.rs"));
    assert!(found.is_empty(), "sdk_owner.rs decides by a provider's name; ask the adapter for a capability instead:\n{}", found.join("\n"));
}

#[test]
fn the_guard_sees_a_branch_on_a_providers_name() {
    let branch = "    if self.worker.provider() == Provider::Codex {\n    // Provider::Codex only in a comment\n    let driver = \"codex-app-server\";\n#[cfg(test)]\n#[cfg(feature = \"codex\")]\nmod codex_tests;\n#[cfg(feature = \"codex\")]";
    assert_eq!(provider_decisions(branch), ["1: if self.worker.provider() == Provider::Codex {", "3: let driver = \"codex-app-server\";", "7: #[cfg(feature = \"codex\")]"],
        "a test module is no decision; a production item behind a provider's feature is");
}
