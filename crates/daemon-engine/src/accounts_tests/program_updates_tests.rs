use super::*;

// spec: program-updates/installing/nothing-else-starts-it [unit]
#[test]
fn a_codex_being_replaced_is_started_by_no_account_check_or_usage_read() {
    use alondra_core::program_updates::{Program, Ran, Record};
    let f = fixture();
    let domain = Arc::new(crate::wiring::open(&f.home).unwrap());
    enable_programs(&domain, &f, Provider::Codex, "/usr/bin:/bin");
    let doubles = alondra_engine_doubles::accounts::of(domain.ports());
    let mut config = AccountsConfig::fresh();
    config.connect(Provider::Codex);
    std::fs::write(alondra_core::options::path_in(&f.home), config.to_toml()).unwrap();
    let catalog = alondra_core::model_catalog::shipped();
    let mut record = Record::default();
    record.checked(Program::Codex, Ok("0.180.0".into()), 0);
    record.press(Program::Codex, "0.163.0", &catalog, true, 0);
    record.begin(Program::Codex, "0.163.0", &catalog, 0);
    record.save(&f.home).unwrap();
    let key = AccountKey::native(Provider::Codex);
    let read_usage = || Codex::of(&*domain).unwrap().probe_matching(&f.home, &key, 1, |_| true);

    check(&*domain, &f.home);
    assert!(read_usage().is_err());
    assert!(doubles.codex_probes().is_empty(), "codex is not started while brew replaces it");

    record.finished(Program::Codex, &Ran::Succeeded, Some("0.180.0"), 1);
    record.save(&f.home).unwrap();
    check(&*domain, &f.home);
    assert_eq!(doubles.codex_probes().len(), 1, "the account is checked once brew ends");
    assert!(read_usage().is_ok());
    assert_eq!(doubles.codex_probes().len(), 2);
}
