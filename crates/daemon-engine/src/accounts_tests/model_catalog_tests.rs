use super::*;

// spec: model-catalog/program-versions/read-again-on-a-new-version [unit]
#[test]
fn a_new_claude_code_makes_alondra_read_the_models_again() {
    let claude = InstalledClaude::new();
    claude.install("2.1.352", &["opus"]);
    claude.check();
    assert_eq!(claude.offered(), ["opus"]);
    claude.install("2.1.354", &["opus", "sonnet"]);
    claude.check();
    assert_eq!(claude.offered(), ["opus", "sonnet"]);
}

// spec: model-catalog/program-versions/same-version-starts-nothing [unit]
#[test]
fn the_same_claude_code_is_not_started_to_read_models_again() {
    let claude = InstalledClaude::new();
    claude.install("2.1.354", &["opus"]);
    claude.check();
    let read = claude.reads();
    for _ in 0..6 {
        claude.check();
    }
    assert_eq!(claude.reads() - read, 0);
}

// spec: model-catalog/program-versions/failed-read-is-tried-again [unit]
#[test]
fn a_model_read_that_fails_keeps_the_models_and_runs_again() {
    let claude = InstalledClaude::new();
    claude.install("2.1.352", &["opus"]);
    claude.check();
    claude.install("2.1.354", &["opus", "sonnet"]);
    let failing = claude.f.user_home.join("reads-fail");
    std::fs::write(&failing, "").unwrap();
    claude.check();
    assert_eq!(claude.offered(), ["opus"]);
    std::fs::remove_file(failing).unwrap();
    claude.check();
    assert_eq!(claude.offered(), ["opus", "sonnet"]);
}

// spec: model-catalog/program-versions/read-again-on-a-new-version [unit]
#[test]
fn a_new_codex_brings_its_models_on_the_next_check() {
    let f = fixture();
    let domain = Arc::new(crate::wiring::open(&f.home).unwrap());
    enable_programs(&domain, &f, Provider::Codex, "/usr/bin:/bin");
    let doubles = alondra_engine_doubles::accounts::of(domain.ports());
    let mut config = AccountsConfig::fresh();
    config.connect(Provider::Codex);
    std::fs::write(alondra_core::options::path_in(&f.home), config.to_toml()).unwrap();
    let mut report = alondra_engine_doubles::accounts::codex_fixture();
    doubles.answer_codex(None, Ok(report.clone()));
    check(&*domain, &f.home);
    assert_eq!(offered(&domain, Provider::Codex), ["fixture-model"]);
    let mut added = report.catalog.models[0].clone();
    added.model = "fixture-model-2".into();
    added.is_default = false;
    report.catalog.models.push(added);
    report.catalog.revision = "after-the-update".into();
    doubles.answer_codex(None, Ok(report));
    check(&*domain, &f.home);
    assert_eq!(offered(&domain, Provider::Codex), ["fixture-model", "fixture-model-2"]);
}

// spec: model-catalog/program-versions/read-again-on-a-new-version [unit]
#[test]
fn a_new_agy_makes_alondra_read_the_models_again() {
    use alondra_core::antigravity_account::Check;
    let f = fixture();
    let bin = f.user_home.parent().unwrap().join("agy-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let agy = bin.join("agy");
    std::fs::write(&agy, "#!/bin/sh\nexit 1\n").unwrap();
    std::fs::set_permissions(&agy, std::fs::Permissions::from_mode(0o700)).unwrap();
    let installed_at = |seconds| std::fs::File::options().write(true).open(&agy).unwrap()
        .set_modified(std::time::UNIX_EPOCH + Duration::from_secs(seconds)).unwrap();
    installed_at(1_000_000);
    let domain = Arc::new(crate::wiring::open(&f.home).unwrap());
    enable_programs(&domain, &f, Provider::Claude, &format!("{}:/usr/bin:/bin", bin.display()));
    let doubles = alondra_engine_doubles::accounts::of(domain.ports());
    let mut config = AccountsConfig::fresh();
    config.connect(Provider::Antigravity);
    std::fs::write(alondra_core::options::path_in(&f.home), config.to_toml()).unwrap();
    check(&*domain, &f.home);
    assert_eq!(offered(&domain, Provider::Antigravity), ["fixture-gemini"]);
    let mut updated = alondra_engine_doubles::accounts::antigravity_fixture();
    if let Check::SignedIn { models, .. } = &mut updated.check {
        let mut added = models[0].clone();
        added.model = "fixture-gemini-2".into();
        added.is_default = false;
        models.push(added);
    }
    doubles.answer_antigravity(None, updated);
    installed_at(2_000_000);
    check(&*domain, &f.home);
    assert_eq!(offered(&domain, Provider::Antigravity), ["fixture-gemini", "fixture-gemini-2"]);
}
