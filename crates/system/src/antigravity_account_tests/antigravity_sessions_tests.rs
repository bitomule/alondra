use super::*;

// spec: antigravity-accounts/account-check/no-prompt-no-sign-in [unit]
// spec: antigravity-sessions/models/each-model-has-its-own-levels [unit]
// spec: antigravity-sessions/models/catalog-from-select-options [unit]
#[test]
fn a_signed_in_google_account_reads_its_catalog_without_a_prompt_or_a_sign_in() {
    let fake = Fake::new();
    let report = check(&fake.probe(Access::Google, json!({}), None, None));
    assert_eq!(report.version, Some(Version(1, 5, 14)));
    let Check::SignedIn { models, native_default } = report.check else { panic!("{:?}", report.check) };
    assert_eq!(native_default.as_deref(), Some("gemini-4-carbon"));
    let neon = models.iter().find(|model| model.model == "gemini-4-neon").unwrap();
    assert_eq!(neon.reasoning_efforts, ["low", "medium", "high", "xhigh"]);
    assert_eq!(neon.display_name, "Gemini 4 Neon");
    assert_eq!(models.iter().map(|model| (model.model.as_str(), model.is_default)).collect::<Vec<_>>(), [("gemini-4-neon", false), ("gemini-4-carbon", true)], "the selected model is the default, not the first offered");
    assert_eq!(models.iter().find(|model| model.model == "gemini-4-carbon").unwrap().reasoning_efforts, ["low", "medium", "high"]);
    let methods = fake.methods();
    assert_eq!(methods, ["initialize", "session/new", "session/set_config_option", "session/close"]);
    assert!(!methods.iter().any(|method| method == "authenticate" || method == "session/prompt"), "{methods:?}");
}
